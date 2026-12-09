-- 服務業模組資料表（前綴 svc_）
CREATE TABLE svc_services (
    id     INTEGER PRIMARY KEY,
    code   TEXT NOT NULL UNIQUE,
    name   TEXT NOT NULL,
    unit   TEXT NOT NULL DEFAULT '小時',
    rate   INTEGER NOT NULL DEFAULT 0 CHECK (rate >= 0)
);

CREATE TABLE svc_projects (
    id               INTEGER PRIMARY KEY,
    code             TEXT NOT NULL UNIQUE,
    name             TEXT NOT NULL,
    counterparty_id  INTEGER NOT NULL REFERENCES counterparties(id),
    budget           INTEGER NOT NULL DEFAULT 0 CHECK (budget >= 0),
    created_at       TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now'))
);

CREATE TABLE svc_invoices (
    id             INTEGER PRIMARY KEY,
    bill_no        TEXT NOT NULL UNIQUE,
    project_id     INTEGER NOT NULL REFERENCES svc_projects(id),
    bill_date      TEXT NOT NULL,
    invoice_format TEXT NOT NULL CHECK (invoice_format IN ('31','32','35')),
    invoice_no     TEXT UNIQUE CHECK (invoice_no IS NULL OR invoice_no GLOB '[A-Z][A-Z][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9]'),
    net            INTEGER NOT NULL CHECK (net > 0),
    tax            INTEGER NOT NULL CHECK (tax >= 0),
    total          INTEGER NOT NULL CHECK (total = net + tax),
    arap_doc_no    TEXT NOT NULL,
    entry_id       INTEGER NOT NULL REFERENCES journal_entries(id)
);

-- 工時與服務紀錄。quantity 為百分之一單位（1.5 小時 = 150）。請款後鎖定。
CREATE TABLE svc_time_entries (
    id           INTEGER PRIMARY KEY,
    work_date    TEXT NOT NULL CHECK (date(work_date) = work_date),
    project_id   INTEGER NOT NULL REFERENCES svc_projects(id),
    service_id   INTEGER NOT NULL REFERENCES svc_services(id),
    staff        TEXT NOT NULL DEFAULT '',
    quantity     INTEGER NOT NULL CHECK (quantity > 0),
    rate         INTEGER NOT NULL CHECK (rate >= 0),
    amount       INTEGER NOT NULL,
    description  TEXT NOT NULL DEFAULT '',
    invoice_id   INTEGER REFERENCES svc_invoices(id)
);

-- 專案直接成本（外包、材料、其他），過帳時標上專案維度
CREATE TABLE svc_costs (
    id               INTEGER PRIMARY KEY,
    cost_date        TEXT NOT NULL,
    project_id       INTEGER NOT NULL REFERENCES svc_projects(id),
    kind             TEXT NOT NULL CHECK (kind IN ('subcontract','material','other')),
    description      TEXT NOT NULL,
    counterparty_id  INTEGER REFERENCES counterparties(id),
    payment          TEXT NOT NULL CHECK (payment IN ('cash','credit')),
    net              INTEGER NOT NULL CHECK (net > 0),
    tax              INTEGER NOT NULL CHECK (tax >= 0),
    invoice_no       TEXT,
    entry_id         INTEGER NOT NULL REFERENCES journal_entries(id),
    arap_doc_no      TEXT
);

-- 已請款的工時不可修改或刪除；未請款的只能刪除重登，不能直接改
CREATE TRIGGER svc_time_update BEFORE UPDATE ON svc_time_entries
WHEN OLD.invoice_id IS NOT NULL
  OR NEW.invoice_id IS NULL
  OR NEW.work_date <> OLD.work_date OR NEW.project_id <> OLD.project_id OR NEW.service_id <> OLD.service_id
  OR NEW.quantity <> OLD.quantity OR NEW.rate <> OLD.rate OR NEW.amount <> OLD.amount
BEGIN SELECT RAISE(ABORT, 'time entry can only be linked to an invoice once'); END;
CREATE TRIGGER svc_time_no_delete_billed BEFORE DELETE ON svc_time_entries
WHEN OLD.invoice_id IS NOT NULL
BEGIN SELECT RAISE(ABORT, 'billed time entry cannot be deleted'); END;
CREATE TRIGGER svc_invoices_immutable BEFORE UPDATE ON svc_invoices BEGIN SELECT RAISE(ABORT, 'service invoice is immutable'); END;
CREATE TRIGGER svc_invoices_no_delete BEFORE DELETE ON svc_invoices BEGIN SELECT RAISE(ABORT, 'service invoice cannot be deleted'); END;
CREATE TRIGGER svc_costs_immutable BEFORE UPDATE ON svc_costs BEGIN SELECT RAISE(ABORT, 'project cost is immutable'); END;
CREATE TRIGGER svc_costs_no_delete BEFORE DELETE ON svc_costs BEGIN SELECT RAISE(ABORT, 'project cost cannot be deleted'); END;
CREATE TRIGGER svc_invoices_audit AFTER INSERT ON svc_invoices
BEGIN
    INSERT INTO audit_log (action, entity, entity_id, detail)
    VALUES ('services.invoice', 'svc_invoice', NEW.id, json_object('bill_no', NEW.bill_no, 'total', NEW.total, 'invoice_no', NEW.invoice_no));
END;
