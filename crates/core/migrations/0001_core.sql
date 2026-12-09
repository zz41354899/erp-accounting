-- 會計核心 schema
-- 金額欄位一律為 INTEGER，單位由 erp_core::money::MINOR_UNIT_SCALE 定義。
-- 所有會計規則在 Rust 服務層檢查一次，在這裡用 trigger 再擋一次，
-- 讓直接下 SQL 也無法寫入不平衡或竄改已過帳的帳。

CREATE TABLE settings (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
);

-- 稽核紀錄（只能新增）
CREATE TABLE audit_log (
    id         INTEGER PRIMARY KEY,
    at         TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')),
    action     TEXT NOT NULL,
    entity     TEXT,
    entity_id  INTEGER,
    detail     TEXT NOT NULL DEFAULT '{}' CHECK (json_valid(detail))
);
CREATE INDEX audit_log_entity ON audit_log(entity, entity_id);
CREATE TRIGGER audit_log_append_only BEFORE UPDATE ON audit_log
BEGIN SELECT RAISE(ABORT, 'audit log is append-only'); END;
CREATE TRIGGER audit_log_no_delete BEFORE DELETE ON audit_log
BEGIN SELECT RAISE(ABORT, 'audit log is append-only'); END;

-- ---------- 自訂欄位 ----------
CREATE TABLE custom_field_defs (
    id          INTEGER PRIMARY KEY,
    entity      TEXT NOT NULL CHECK (entity IN ('account','counterparty','journal_entry')),
    key         TEXT NOT NULL CHECK (key GLOB '[a-z_]*' AND length(key) BETWEEN 1 AND 40),
    label       TEXT NOT NULL,
    field_type  TEXT NOT NULL CHECK (field_type IN ('text','number','date','bool','select')),
    required    INTEGER NOT NULL DEFAULT 0 CHECK (required IN (0,1)),
    options     TEXT NOT NULL DEFAULT '[]' CHECK (json_valid(options) AND json_type(options) = 'array'),
    UNIQUE (entity, key)
);

-- ---------- 會計科目 ----------
CREATE TABLE accounts (
    id          INTEGER PRIMARY KEY,
    code        TEXT NOT NULL UNIQUE,
    name        TEXT NOT NULL,
    kind        TEXT NOT NULL CHECK (kind IN ('asset','liability','equity','revenue','expense')),
    -- 正常餘額方向：debit / credit（備抵科目與正常方向相反，例如累計折舊）
    normal_side TEXT NOT NULL CHECK (normal_side IN ('debit','credit')),
    parent_id   INTEGER REFERENCES accounts(id),
    is_postable INTEGER NOT NULL DEFAULT 1 CHECK (is_postable IN (0,1)),
    is_active   INTEGER NOT NULL DEFAULT 1 CHECK (is_active IN (0,1)),
    extra       TEXT NOT NULL DEFAULT '{}' CHECK (json_valid(extra) AND json_type(extra) = 'object')
);
CREATE INDEX accounts_parent ON accounts(parent_id);

-- 已有分錄的科目不能改代碼、類別或改成彙總科目
CREATE TRIGGER accounts_lock_used BEFORE UPDATE OF code, kind, normal_side, is_postable ON accounts
WHEN EXISTS (SELECT 1 FROM journal_lines WHERE account_id = OLD.id)
 AND (NEW.code <> OLD.code OR NEW.kind <> OLD.kind OR NEW.normal_side <> OLD.normal_side OR NEW.is_postable <> OLD.is_postable)
BEGIN SELECT RAISE(ABORT, 'account already has postings; code, kind and postable flag are locked'); END;
CREATE TRIGGER accounts_no_delete_used BEFORE DELETE ON accounts
WHEN EXISTS (SELECT 1 FROM journal_lines WHERE account_id = OLD.id)
BEGIN SELECT RAISE(ABORT, 'account already has postings and cannot be deleted'); END;
CREATE TRIGGER accounts_audit_insert AFTER INSERT ON accounts
BEGIN INSERT INTO audit_log (action, entity, entity_id, detail) VALUES ('account.create', 'account', NEW.id, json_object('code', NEW.code, 'name', NEW.name)); END;
CREATE TRIGGER accounts_audit_update AFTER UPDATE ON accounts
BEGIN INSERT INTO audit_log (action, entity, entity_id, detail) VALUES ('account.update', 'account', NEW.id,
    json_object('code', NEW.code, 'name', NEW.name, 'old_name', OLD.name, 'is_active', NEW.is_active)); END;

-- 科目角色：系統流程（應收、應付、稅額、結轉…）用角色找科目，不寫死代碼
CREATE TABLE account_roles (
    role        TEXT PRIMARY KEY,
    account_id  INTEGER NOT NULL REFERENCES accounts(id)
);

-- ---------- 會計期間（月）。closed 之後完全鎖定，不可重新開啟 ----------
CREATE TABLE periods (
    period     TEXT PRIMARY KEY CHECK (period GLOB '[0-9][0-9][0-9][0-9]-[0-1][0-9]'),
    status     TEXT NOT NULL DEFAULT 'open' CHECK (status IN ('open','closed')),
    closed_at  TEXT
);
CREATE TRIGGER periods_no_reopen BEFORE UPDATE ON periods
WHEN OLD.status = 'closed'
BEGIN SELECT RAISE(ABORT, 'period is closed and cannot be reopened'); END;
CREATE TRIGGER periods_no_delete BEFORE DELETE ON periods
BEGIN SELECT RAISE(ABORT, 'periods cannot be deleted'); END;
CREATE TRIGGER periods_audit_close AFTER UPDATE OF status ON periods
WHEN NEW.status = 'closed'
BEGIN INSERT INTO audit_log (action, entity, detail) VALUES ('period.close', 'period', json_object('period', NEW.period)); END;

-- ---------- 傳票 ----------
-- 生命週期：draft（草稿，可改可刪）→ posted（已過帳，永久不可變）。
-- 只有借貸平衡的草稿能轉成 posted，由 trigger 在資料庫層檢查。
CREATE TABLE journal_entries (
    id           INTEGER PRIMARY KEY,
    status       TEXT NOT NULL DEFAULT 'draft' CHECK (status IN ('draft','posted')),
    entry_no     TEXT UNIQUE,                       -- 過帳時編號
    entry_date   TEXT NOT NULL CHECK (date(entry_date) = entry_date),
    period       TEXT NOT NULL CHECK (period = substr(entry_date, 1, 7)),
    description  TEXT NOT NULL,
    source       TEXT NOT NULL DEFAULT 'manual',
    reverses_id  INTEGER UNIQUE REFERENCES journal_entries(id), -- 一張傳票只能被沖銷一次
    extra        TEXT NOT NULL DEFAULT '{}' CHECK (json_valid(extra) AND json_type(extra) = 'object'),
    created_at   TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')),
    posted_at    TEXT,
    CHECK ((status = 'draft' AND entry_no IS NULL AND posted_at IS NULL)
        OR (status = 'posted' AND entry_no IS NOT NULL AND posted_at IS NOT NULL))
);
CREATE INDEX journal_entries_period ON journal_entries(period, status);

CREATE TABLE journal_lines (
    id          INTEGER PRIMARY KEY,
    entry_id    INTEGER NOT NULL REFERENCES journal_entries(id),
    line_no     INTEGER NOT NULL,
    account_id  INTEGER NOT NULL REFERENCES accounts(id),
    debit       INTEGER NOT NULL DEFAULT 0 CHECK (debit  >= 0),
    credit      INTEGER NOT NULL DEFAULT 0 CHECK (credit >= 0),
    memo        TEXT,
    CHECK ((debit > 0 AND credit = 0) OR (credit > 0 AND debit = 0)),
    UNIQUE (entry_id, line_no)
);
CREATE INDEX journal_lines_account ON journal_lines(account_id);

-- 新增傳票只能是草稿，且期間不能已關帳
CREATE TRIGGER journal_entries_insert_draft_only BEFORE INSERT ON journal_entries
WHEN NEW.status <> 'draft'
BEGIN SELECT RAISE(ABORT, 'journal entries must be created as draft and then posted'); END;
CREATE TRIGGER journal_entries_insert_closed BEFORE INSERT ON journal_entries
WHEN (SELECT status FROM periods WHERE period = NEW.period) = 'closed'
BEGIN SELECT RAISE(ABORT, 'period is closed'); END;

-- 已過帳傳票完全不可變
CREATE TRIGGER journal_entries_posted_immutable BEFORE UPDATE ON journal_entries
WHEN OLD.status = 'posted'
BEGIN SELECT RAISE(ABORT, 'posted journal entry is immutable; post a reversing entry instead'); END;
CREATE TRIGGER journal_entries_posted_no_delete BEFORE DELETE ON journal_entries
WHEN OLD.status = 'posted'
BEGIN SELECT RAISE(ABORT, 'posted journal entry cannot be deleted'); END;

-- 草稿改到已關帳期間也不行
CREATE TRIGGER journal_entries_draft_closed BEFORE UPDATE ON journal_entries
WHEN OLD.status = 'draft' AND (SELECT status FROM periods WHERE period = NEW.period) = 'closed'
BEGIN SELECT RAISE(ABORT, 'period is closed'); END;

-- 過帳檢查：借貸平衡、至少兩行、金額大於零、期間開放
CREATE TRIGGER journal_entries_post_check BEFORE UPDATE OF status ON journal_entries
WHEN OLD.status = 'draft' AND NEW.status = 'posted'
BEGIN
    SELECT RAISE(ABORT, 'journal entry needs at least two lines')
    WHERE (SELECT COUNT(*) FROM journal_lines WHERE entry_id = NEW.id) < 2;
    SELECT RAISE(ABORT, 'journal entry is not balanced')
    WHERE (SELECT COALESCE(SUM(debit), 0) FROM journal_lines WHERE entry_id = NEW.id)
       <> (SELECT COALESCE(SUM(credit), 0) FROM journal_lines WHERE entry_id = NEW.id);
    SELECT RAISE(ABORT, 'period must exist and be open')
    WHERE COALESCE((SELECT status FROM periods WHERE period = NEW.period), 'missing') <> 'open';
END;
CREATE TRIGGER journal_entries_audit_post AFTER UPDATE OF status ON journal_entries
WHEN OLD.status = 'draft' AND NEW.status = 'posted'
BEGIN
    INSERT INTO audit_log (action, entity, entity_id, detail)
    VALUES (CASE WHEN NEW.reverses_id IS NULL THEN 'journal.post' ELSE 'journal.reverse' END,
            'journal_entry', NEW.id,
            json_object('entry_no', NEW.entry_no, 'source', NEW.source, 'reverses_id', NEW.reverses_id,
                        'amount', (SELECT SUM(debit) FROM journal_lines WHERE entry_id = NEW.id)));
END;

-- 分錄只能在草稿階段新增或刪除，任何時候都不能直接修改
CREATE TRIGGER journal_lines_insert_draft_only BEFORE INSERT ON journal_lines
WHEN (SELECT status FROM journal_entries WHERE id = NEW.entry_id) <> 'draft'
BEGIN SELECT RAISE(ABORT, 'lines can only be added to draft entries'); END;
CREATE TRIGGER journal_lines_postable_account BEFORE INSERT ON journal_lines
WHEN (SELECT is_postable FROM accounts WHERE id = NEW.account_id) <> 1
  OR (SELECT is_active FROM accounts WHERE id = NEW.account_id) <> 1
BEGIN SELECT RAISE(ABORT, 'account is not an active postable account'); END;
CREATE TRIGGER journal_lines_immutable BEFORE UPDATE ON journal_lines
BEGIN SELECT RAISE(ABORT, 'journal line is immutable; delete and re-add while draft'); END;
CREATE TRIGGER journal_lines_no_delete_posted BEFORE DELETE ON journal_lines
WHEN (SELECT status FROM journal_entries WHERE id = OLD.entry_id) = 'posted'
BEGIN SELECT RAISE(ABORT, 'lines of a posted entry cannot be deleted'); END;

-- ---------- 分析維度（部門、專案、門市、成本中心…由使用者自訂） ----------
CREATE TABLE dimension_types (
    id    INTEGER PRIMARY KEY,
    code  TEXT NOT NULL UNIQUE,
    name  TEXT NOT NULL
);
CREATE TABLE dimension_values (
    id         INTEGER PRIMARY KEY,
    type_id    INTEGER NOT NULL REFERENCES dimension_types(id),
    code       TEXT NOT NULL,
    name       TEXT NOT NULL,
    is_active  INTEGER NOT NULL DEFAULT 1 CHECK (is_active IN (0,1)),
    UNIQUE (type_id, code)
);
-- 每行每種維度最多一個值
CREATE TABLE journal_line_dimensions (
    line_id   INTEGER NOT NULL REFERENCES journal_lines(id),
    type_id   INTEGER NOT NULL REFERENCES dimension_types(id),
    value_id  INTEGER NOT NULL REFERENCES dimension_values(id),
    PRIMARY KEY (line_id, type_id)
);
CREATE INDEX journal_line_dimensions_value ON journal_line_dimensions(value_id);
CREATE TRIGGER jld_type_matches BEFORE INSERT ON journal_line_dimensions
WHEN (SELECT type_id FROM dimension_values WHERE id = NEW.value_id) <> NEW.type_id
BEGIN SELECT RAISE(ABORT, 'dimension value does not belong to dimension type'); END;
CREATE TRIGGER jld_insert_draft_only BEFORE INSERT ON journal_line_dimensions
WHEN (SELECT e.status FROM journal_lines l JOIN journal_entries e ON e.id = l.entry_id WHERE l.id = NEW.line_id) <> 'draft'
BEGIN SELECT RAISE(ABORT, 'dimensions can only be set on draft entries'); END;
CREATE TRIGGER jld_immutable BEFORE UPDATE ON journal_line_dimensions
BEGIN SELECT RAISE(ABORT, 'line dimension is immutable'); END;
CREATE TRIGGER jld_no_delete_posted BEFORE DELETE ON journal_line_dimensions
WHEN (SELECT e.status FROM journal_lines l JOIN journal_entries e ON e.id = l.entry_id WHERE l.id = OLD.line_id) = 'posted'
BEGIN SELECT RAISE(ABORT, 'dimensions of a posted entry cannot be deleted'); END;

-- ---------- 關帳快照 ----------
CREATE TABLE period_balances (
    period        TEXT NOT NULL REFERENCES periods(period),
    account_id    INTEGER NOT NULL REFERENCES accounts(id),
    debit_total   INTEGER NOT NULL,
    credit_total  INTEGER NOT NULL,
    closing       INTEGER NOT NULL,   -- 借方為正的期末累計餘額
    PRIMARY KEY (period, account_id)
);
CREATE TRIGGER period_balances_immutable BEFORE UPDATE ON period_balances
BEGIN SELECT RAISE(ABORT, 'period balance snapshot is immutable'); END;
CREATE TRIGGER period_balances_no_delete BEFORE DELETE ON period_balances
BEGIN SELECT RAISE(ABORT, 'period balance snapshot cannot be deleted'); END;

-- 只報告已過帳資料的檢視
CREATE VIEW posted_lines AS
SELECT l.*, e.entry_no, e.entry_date, e.period, e.description, e.source, e.reverses_id
FROM journal_lines l JOIN journal_entries e ON e.id = l.entry_id
WHERE e.status = 'posted';
