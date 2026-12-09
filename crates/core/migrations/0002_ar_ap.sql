-- 應收應付帳款
CREATE TABLE counterparties (
    id        INTEGER PRIMARY KEY,
    code      TEXT NOT NULL UNIQUE,
    name      TEXT NOT NULL,
    tax_id    TEXT,                 -- 統一編號
    kind      TEXT NOT NULL CHECK (kind IN ('customer','vendor','both')),
    extra     TEXT NOT NULL DEFAULT '{}' CHECK (json_valid(extra))
);

-- 應收單（receivable）與應付單（payable）。成立即過帳，之後不可修改。
CREATE TABLE ar_ap_documents (
    id               INTEGER PRIMARY KEY,
    doc_no           TEXT NOT NULL UNIQUE,
    kind             TEXT NOT NULL CHECK (kind IN ('receivable','payable')),
    counterparty_id  INTEGER NOT NULL REFERENCES counterparties(id),
    doc_date         TEXT NOT NULL,
    due_date         TEXT NOT NULL,
    description      TEXT NOT NULL,
    invoice_no       TEXT,           -- 發票號碼（只做註記）
    net              INTEGER NOT NULL CHECK (net > 0),
    tax              INTEGER NOT NULL DEFAULT 0 CHECK (tax >= 0),
    total            INTEGER NOT NULL CHECK (total = net + tax),
    entry_id         INTEGER NOT NULL REFERENCES journal_entries(id),
    source           TEXT NOT NULL
);
CREATE INDEX ar_ap_documents_cp ON ar_ap_documents(counterparty_id);

-- 收款與付款沖帳
CREATE TABLE ar_ap_settlements (
    id           INTEGER PRIMARY KEY,
    document_id  INTEGER NOT NULL REFERENCES ar_ap_documents(id),
    settle_date  TEXT NOT NULL,
    amount       INTEGER NOT NULL CHECK (amount > 0),
    account_id   INTEGER NOT NULL REFERENCES accounts(id),
    entry_id     INTEGER NOT NULL REFERENCES journal_entries(id)
);
CREATE INDEX ar_ap_settlements_doc ON ar_ap_settlements(document_id);

CREATE TRIGGER ar_ap_documents_immutable BEFORE UPDATE ON ar_ap_documents
BEGIN SELECT RAISE(ABORT, 'posted document is immutable'); END;
CREATE TRIGGER ar_ap_documents_no_delete BEFORE DELETE ON ar_ap_documents
BEGIN SELECT RAISE(ABORT, 'posted document cannot be deleted'); END;
CREATE TRIGGER ar_ap_settlements_immutable BEFORE UPDATE ON ar_ap_settlements
BEGIN SELECT RAISE(ABORT, 'settlement is immutable'); END;
CREATE TRIGGER ar_ap_settlements_no_delete BEFORE DELETE ON ar_ap_settlements
BEGIN SELECT RAISE(ABORT, 'settlement cannot be deleted'); END;


CREATE TRIGGER ar_ap_documents_audit AFTER INSERT ON ar_ap_documents
BEGIN
    INSERT INTO audit_log (action, entity, entity_id, detail)
    VALUES ('document.create', 'ar_ap_document', NEW.id, json_object('doc_no', NEW.doc_no, 'kind', NEW.kind, 'total', NEW.total));
END;
CREATE TRIGGER ar_ap_settlements_audit AFTER INSERT ON ar_ap_settlements
BEGIN
    INSERT INTO audit_log (action, entity, entity_id, detail)
    VALUES ('document.settle', 'ar_ap_document', NEW.document_id, json_object('amount', NEW.amount, 'date', NEW.settle_date));
END;
