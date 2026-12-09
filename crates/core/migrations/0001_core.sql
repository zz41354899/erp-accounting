-- 會計核心 schema（M0）
-- 金額欄位一律為 INTEGER，單位由 erp_core::money::MINOR_UNIT_SCALE 定義。

CREATE TABLE settings (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
);

-- 會計科目（樹狀）
CREATE TABLE accounts (
    id          INTEGER PRIMARY KEY,
    code        TEXT NOT NULL UNIQUE,
    name        TEXT NOT NULL,
    -- asset / liability / equity / revenue / expense
    kind        TEXT NOT NULL CHECK (kind IN ('asset','liability','equity','revenue','expense')),
    parent_id   INTEGER REFERENCES accounts(id),
    is_postable INTEGER NOT NULL DEFAULT 1 CHECK (is_postable IN (0,1)),
    is_active   INTEGER NOT NULL DEFAULT 1 CHECK (is_active IN (0,1)),
    extra       TEXT NOT NULL DEFAULT '{}' CHECK (json_valid(extra))
);

-- 會計期間（月）。closed 之後完全鎖定，不可重新開啟。
CREATE TABLE periods (
    period     TEXT PRIMARY KEY CHECK (period GLOB '[0-9][0-9][0-9][0-9]-[0-1][0-9]'),
    status     TEXT NOT NULL DEFAULT 'open' CHECK (status IN ('open','closed')),
    closed_at  TEXT
);

CREATE TRIGGER periods_no_reopen
BEFORE UPDATE OF status ON periods
WHEN OLD.status = 'closed'
BEGIN
    SELECT RAISE(ABORT, 'period is closed and cannot be reopened');
END;

CREATE TRIGGER periods_no_delete_closed
BEFORE DELETE ON periods
WHEN OLD.status = 'closed'
BEGIN
    SELECT RAISE(ABORT, 'closed period cannot be deleted');
END;

-- 傳票（已過帳即不可修改，更正須開沖銷傳票）
CREATE TABLE journal_entries (
    id           INTEGER PRIMARY KEY,
    entry_no     TEXT NOT NULL UNIQUE,
    entry_date   TEXT NOT NULL,
    period       TEXT NOT NULL REFERENCES periods(period),
    description  TEXT NOT NULL,
    source       TEXT NOT NULL DEFAULT 'manual',
    reverses_id  INTEGER REFERENCES journal_entries(id),
    posted_at    TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now'))
);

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

-- 分析維度（部門、專案、門市、成本中心…由使用者自訂）
CREATE TABLE dimension_types (
    id    INTEGER PRIMARY KEY,
    code  TEXT NOT NULL UNIQUE,
    name  TEXT NOT NULL
);
CREATE TABLE dimension_values (
    id       INTEGER PRIMARY KEY,
    type_id  INTEGER NOT NULL REFERENCES dimension_types(id),
    code     TEXT NOT NULL,
    name     TEXT NOT NULL,
    UNIQUE (type_id, code)
);
CREATE TABLE journal_line_dimensions (
    line_id   INTEGER NOT NULL REFERENCES journal_lines(id),
    value_id  INTEGER NOT NULL REFERENCES dimension_values(id),
    PRIMARY KEY (line_id, value_id)
);

-- 關帳快照：關帳時寫入每個科目當期借貸合計與期末餘額
CREATE TABLE period_balances (
    period        TEXT NOT NULL REFERENCES periods(period),
    account_id    INTEGER NOT NULL REFERENCES accounts(id),
    debit_total   INTEGER NOT NULL,
    credit_total  INTEGER NOT NULL,
    closing       INTEGER NOT NULL,
    PRIMARY KEY (period, account_id)
);

-- 稽核紀錄（只能新增）
CREATE TABLE audit_log (
    id         INTEGER PRIMARY KEY,
    at         TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')),
    action     TEXT NOT NULL,
    detail     TEXT NOT NULL DEFAULT '{}' CHECK (json_valid(detail))
);

-- ---------- 鎖定規則（資料庫層的最後防線） ----------

CREATE TRIGGER journal_entries_immutable
BEFORE UPDATE ON journal_entries
BEGIN
    SELECT RAISE(ABORT, 'posted journal entry is immutable; post a reversing entry instead');
END;
CREATE TRIGGER journal_entries_no_delete
BEFORE DELETE ON journal_entries
BEGIN
    SELECT RAISE(ABORT, 'posted journal entry cannot be deleted');
END;
CREATE TRIGGER journal_lines_immutable
BEFORE UPDATE ON journal_lines
BEGIN
    SELECT RAISE(ABORT, 'journal line is immutable');
END;
CREATE TRIGGER journal_lines_no_delete
BEFORE DELETE ON journal_lines
BEGIN
    SELECT RAISE(ABORT, 'journal line cannot be deleted');
END;
CREATE TRIGGER journal_entries_closed_period
BEFORE INSERT ON journal_entries
WHEN (SELECT status FROM periods WHERE period = NEW.period) = 'closed'
BEGIN
    SELECT RAISE(ABORT, 'period is closed');
END;
CREATE TRIGGER period_balances_immutable
BEFORE UPDATE ON period_balances
BEGIN
    SELECT RAISE(ABORT, 'period balance snapshot is immutable');
END;
CREATE TRIGGER period_balances_no_delete
BEFORE DELETE ON period_balances
BEGIN
    SELECT RAISE(ABORT, 'period balance snapshot cannot be deleted');
END;
CREATE TRIGGER audit_log_append_only
BEFORE UPDATE ON audit_log
BEGIN
    SELECT RAISE(ABORT, 'audit log is append-only');
END;
CREATE TRIGGER audit_log_no_delete
BEFORE DELETE ON audit_log
BEGIN
    SELECT RAISE(ABORT, 'audit log is append-only');
END;
