-- 營建業模組資料表（前綴 con_）。
-- 收入認列：完工比例法（成本比例法）。工程成本發生時即列為費用，按「累計成本 ÷ 預估總成本」認列工程收入，
-- 累計認列收入記合約資產，估驗計價記合約負債，每次認列時依工程互抵，只留淨額。預估虧損立即認列。

CREATE TABLE con_projects (
    id               INTEGER PRIMARY KEY,
    code             TEXT NOT NULL UNIQUE,
    name             TEXT NOT NULL,
    customer_id      INTEGER NOT NULL REFERENCES counterparties(id),
    -- 合約總價（未稅），追加減帳時更新
    contract_amount  INTEGER NOT NULL CHECK (contract_amount > 0),
    -- 業主保留款比例（萬分比，例如 500 = 5%）
    retention_bp     INTEGER NOT NULL DEFAULT 0 CHECK (retention_bp BETWEEN 0 AND 3000),
    start_date       TEXT NOT NULL CHECK (date(start_date) = start_date),
    end_date         TEXT CHECK (end_date IS NULL OR date(end_date) = end_date),
    site             TEXT NOT NULL DEFAULT '',
    status           TEXT NOT NULL DEFAULT 'active' CHECK (status IN ('active','completed')),
    completed_date   TEXT
);

-- 預算（預估總成本）依成本類別
CREATE TABLE con_budgets (
    project_id  INTEGER NOT NULL REFERENCES con_projects(id),
    category    TEXT NOT NULL CHECK (category IN ('material','subcontract','labor','equipment','other')),
    amount      INTEGER NOT NULL CHECK (amount >= 0),
    PRIMARY KEY (project_id, category)
);

-- 合約變更與預算修正紀錄
CREATE TABLE con_revisions (
    id               INTEGER PRIMARY KEY,
    project_id       INTEGER NOT NULL REFERENCES con_projects(id),
    revised_at       TEXT NOT NULL DEFAULT (datetime('now')),
    contract_amount  INTEGER NOT NULL,
    est_cost         INTEGER NOT NULL,
    memo             TEXT NOT NULL DEFAULT ''
);

CREATE TABLE con_costs (
    id               INTEGER PRIMARY KEY,
    doc_no           TEXT NOT NULL UNIQUE,
    project_id       INTEGER NOT NULL REFERENCES con_projects(id),
    cost_date        TEXT NOT NULL CHECK (date(cost_date) = cost_date),
    category         TEXT NOT NULL CHECK (category IN ('material','subcontract','labor','equipment','other')),
    counterparty_id  INTEGER REFERENCES counterparties(id),
    payment          TEXT NOT NULL CHECK (payment IN ('cash','credit')),
    invoice_no       TEXT CHECK (invoice_no IS NULL OR invoice_no GLOB '[A-Z][A-Z][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9]'),
    net              INTEGER NOT NULL CHECK (net > 0),
    tax              INTEGER NOT NULL CHECK (tax >= 0),
    deductible       INTEGER NOT NULL CHECK (deductible IN (0,1)),
    -- 對下包保留的款項（只有賒帳可保留）
    retention        INTEGER NOT NULL DEFAULT 0 CHECK (retention >= 0 AND retention <= net),
    entry_id         INTEGER NOT NULL REFERENCES journal_entries(id),
    arap_doc_no      TEXT,
    memo             TEXT NOT NULL DEFAULT ''
);
CREATE INDEX con_costs_project ON con_costs(project_id, cost_date);

-- 估驗計價（請款）
CREATE TABLE con_billings (
    id           INTEGER PRIMARY KEY,
    bill_no      TEXT NOT NULL UNIQUE,
    project_id   INTEGER NOT NULL REFERENCES con_projects(id),
    seq          INTEGER NOT NULL,
    bill_date    TEXT NOT NULL CHECK (date(bill_date) = bill_date),
    amount       INTEGER NOT NULL CHECK (amount > 0),
    tax          INTEGER NOT NULL CHECK (tax >= 0),
    retention    INTEGER NOT NULL CHECK (retention >= 0 AND retention < amount),
    invoice_no   TEXT CHECK (invoice_no IS NULL OR invoice_no GLOB '[A-Z][A-Z][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9]'),
    arap_doc_no  TEXT NOT NULL,
    entry_id     INTEGER REFERENCES journal_entries(id),
    memo         TEXT NOT NULL DEFAULT '',
    UNIQUE (project_id, seq)
);
CREATE UNIQUE INDEX con_billings_invoice ON con_billings(invoice_no) WHERE invoice_no IS NOT NULL;

-- 保留款收回（業主）與支付（下包），轉為一般應收應付單據
CREATE TABLE con_retention_releases (
    id               INTEGER PRIMARY KEY,
    kind             TEXT NOT NULL CHECK (kind IN ('receivable','payable')),
    project_id       INTEGER NOT NULL REFERENCES con_projects(id),
    counterparty_id  INTEGER NOT NULL REFERENCES counterparties(id),
    release_date     TEXT NOT NULL CHECK (date(release_date) = release_date),
    amount           INTEGER NOT NULL CHECK (amount > 0),
    arap_doc_no      TEXT NOT NULL
);

-- 收入認列（每次認列一筆，累計數）
CREATE TABLE con_recognitions (
    id               INTEGER PRIMARY KEY,
    project_id       INTEGER NOT NULL REFERENCES con_projects(id),
    as_of            TEXT NOT NULL CHECK (date(as_of) = as_of),
    contract_amount  INTEGER NOT NULL,
    est_cost         INTEGER NOT NULL,
    cum_cost         INTEGER NOT NULL,
    -- 完工比例（萬分比，顯示用；金額以精確比例計算）
    pct_bp           INTEGER NOT NULL CHECK (pct_bp BETWEEN 0 AND 10000),
    cum_revenue      INTEGER NOT NULL,
    cum_billed       INTEGER NOT NULL,
    -- 合約資產與合約負債互抵的累計金額
    cum_offset       INTEGER NOT NULL,
    -- 虧損性合約負債準備餘額
    provision        INTEGER NOT NULL CHECK (provision >= 0),
    entry_id         INTEGER REFERENCES journal_entries(id)
);
CREATE INDEX con_recognitions_project ON con_recognitions(project_id, id);

CREATE TRIGGER con_costs_immutable BEFORE UPDATE ON con_costs BEGIN SELECT RAISE(ABORT, 'construction cost is immutable'); END;
CREATE TRIGGER con_costs_no_delete BEFORE DELETE ON con_costs BEGIN SELECT RAISE(ABORT, 'construction cost cannot be deleted'); END;
CREATE TRIGGER con_billings_immutable BEFORE UPDATE ON con_billings BEGIN SELECT RAISE(ABORT, 'billing is immutable'); END;
CREATE TRIGGER con_billings_no_delete BEFORE DELETE ON con_billings BEGIN SELECT RAISE(ABORT, 'billing cannot be deleted'); END;
CREATE TRIGGER con_releases_immutable BEFORE UPDATE ON con_retention_releases BEGIN SELECT RAISE(ABORT, 'retention release is immutable'); END;
CREATE TRIGGER con_releases_no_delete BEFORE DELETE ON con_retention_releases BEGIN SELECT RAISE(ABORT, 'retention release cannot be deleted'); END;
CREATE TRIGGER con_recognitions_immutable BEFORE UPDATE ON con_recognitions BEGIN SELECT RAISE(ABORT, 'recognition is immutable'); END;
CREATE TRIGGER con_recognitions_no_delete BEFORE DELETE ON con_recognitions BEGIN SELECT RAISE(ABORT, 'recognition cannot be deleted'); END;
CREATE TRIGGER con_revisions_immutable BEFORE UPDATE ON con_revisions BEGIN SELECT RAISE(ABORT, 'revision is immutable'); END;
CREATE TRIGGER con_projects_no_delete BEFORE DELETE ON con_projects BEGIN SELECT RAISE(ABORT, 'project cannot be deleted'); END;
CREATE TRIGGER con_projects_completed BEFORE UPDATE ON con_projects
WHEN OLD.status = 'completed' AND (NEW.contract_amount <> OLD.contract_amount OR NEW.status <> OLD.status)
BEGIN SELECT RAISE(ABORT, 'completed project cannot change'); END;

CREATE TRIGGER con_projects_audit AFTER UPDATE ON con_projects
BEGIN
    INSERT INTO audit_log (action, entity, entity_id, detail)
    VALUES ('construction.project.update', 'con_project', NEW.id,
            json_object('code', NEW.code, 'contract_amount', NEW.contract_amount, 'status', NEW.status));
END;
CREATE TRIGGER con_billings_audit AFTER INSERT ON con_billings
BEGIN
    INSERT INTO audit_log (action, entity, entity_id, detail)
    VALUES ('construction.billing', 'con_billing', NEW.id, json_object('bill_no', NEW.bill_no, 'amount', NEW.amount));
END;
CREATE TRIGGER con_recognitions_audit AFTER INSERT ON con_recognitions
BEGIN
    INSERT INTO audit_log (action, entity, entity_id, detail)
    VALUES ('construction.recognition', 'con_recognition', NEW.id, json_object('project_id', NEW.project_id, 'as_of', NEW.as_of, 'cum_revenue', NEW.cum_revenue));
END;
