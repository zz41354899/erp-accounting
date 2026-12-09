-- 買賣業模組資料表（前綴 trd_）。單據一經成立即過帳，之後不可修改，更正請開退貨單。

CREATE TABLE trd_products (
    id          INTEGER PRIMARY KEY,
    sku         TEXT NOT NULL UNIQUE,
    name        TEXT NOT NULL,
    unit        TEXT NOT NULL DEFAULT '個',
    sale_price  INTEGER NOT NULL DEFAULT 0 CHECK (sale_price >= 0),
    is_active   INTEGER NOT NULL DEFAULT 1 CHECK (is_active IN (0,1))
);

CREATE TABLE trd_documents (
    id               INTEGER PRIMARY KEY,
    doc_no           TEXT NOT NULL UNIQUE,
    kind             TEXT NOT NULL CHECK (kind IN ('purchase','sale','purchase_return','sales_return')),
    doc_date         TEXT NOT NULL CHECK (date(doc_date) = doc_date),
    counterparty_id  INTEGER REFERENCES counterparties(id),
    payment          TEXT NOT NULL CHECK (payment IN ('cash','credit')),
    ref_doc_id       INTEGER REFERENCES trd_documents(id),
    invoice_format   TEXT NOT NULL CHECK (invoice_format IN ('21','22','23','24','25','31','32','33','34','35')),
    invoice_no       TEXT CHECK (invoice_no IS NULL OR invoice_no GLOB '[A-Z][A-Z][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9]'),
    tax_type         TEXT NOT NULL DEFAULT '1' CHECK (tax_type IN ('1','2','3')),
    deduction_code   TEXT CHECK (deduction_code IS NULL OR deduction_code IN ('1','2','3','4')),
    net              INTEGER NOT NULL CHECK (net > 0),
    tax              INTEGER NOT NULL CHECK (tax >= 0),
    total            INTEGER NOT NULL CHECK (total = net + tax),
    cost_total       INTEGER NOT NULL DEFAULT 0,
    entry_id         INTEGER NOT NULL REFERENCES journal_entries(id),
    cost_entry_id    INTEGER REFERENCES journal_entries(id),
    arap_doc_no      TEXT,
    memo             TEXT,
    CHECK ((kind IN ('sales_return','purchase_return')) = (ref_doc_id IS NOT NULL))
);
CREATE UNIQUE INDEX trd_documents_sale_invoice ON trd_documents(invoice_no) WHERE kind = 'sale' AND invoice_no IS NOT NULL;
CREATE INDEX trd_documents_date ON trd_documents(doc_date);

CREATE TABLE trd_document_lines (
    id           INTEGER PRIMARY KEY,
    document_id  INTEGER NOT NULL REFERENCES trd_documents(id),
    line_no      INTEGER NOT NULL,
    product_id   INTEGER NOT NULL REFERENCES trd_products(id),
    qty          INTEGER NOT NULL CHECK (qty > 0),
    unit_price   INTEGER NOT NULL CHECK (unit_price >= 0),
    amount       INTEGER NOT NULL CHECK (amount = qty * unit_price),
    cost_amount  INTEGER NOT NULL DEFAULT 0,
    UNIQUE (document_id, line_no)
);

-- 庫存異動（移動加權平均）。qty、cost_amount 有正負號；balance_* 為異動後結存。
CREATE TABLE trd_stock_moves (
    id            INTEGER PRIMARY KEY,
    product_id    INTEGER NOT NULL REFERENCES trd_products(id),
    document_id   INTEGER NOT NULL REFERENCES trd_documents(id),
    move_date     TEXT NOT NULL,
    qty           INTEGER NOT NULL CHECK (qty <> 0),
    cost_amount   INTEGER NOT NULL,
    balance_qty   INTEGER NOT NULL CHECK (balance_qty >= 0),
    balance_cost  INTEGER NOT NULL CHECK (balance_cost >= 0),
    CHECK (balance_qty > 0 OR balance_cost = 0)
);
CREATE INDEX trd_stock_moves_product ON trd_stock_moves(product_id, id);

CREATE TRIGGER trd_documents_immutable BEFORE UPDATE ON trd_documents BEGIN SELECT RAISE(ABORT, 'trading document is immutable'); END;
CREATE TRIGGER trd_documents_no_delete BEFORE DELETE ON trd_documents BEGIN SELECT RAISE(ABORT, 'trading document cannot be deleted'); END;
CREATE TRIGGER trd_lines_immutable BEFORE UPDATE ON trd_document_lines BEGIN SELECT RAISE(ABORT, 'trading line is immutable'); END;
CREATE TRIGGER trd_lines_no_delete BEFORE DELETE ON trd_document_lines BEGIN SELECT RAISE(ABORT, 'trading line cannot be deleted'); END;
CREATE TRIGGER trd_moves_immutable BEFORE UPDATE ON trd_stock_moves BEGIN SELECT RAISE(ABORT, 'stock move is immutable'); END;
CREATE TRIGGER trd_moves_no_delete BEFORE DELETE ON trd_stock_moves BEGIN SELECT RAISE(ABORT, 'stock move cannot be deleted'); END;
-- 結存必須接續同商品上一筆異動
CREATE TRIGGER trd_moves_chain BEFORE INSERT ON trd_stock_moves
WHEN NEW.balance_qty <> COALESCE((SELECT balance_qty FROM trd_stock_moves WHERE product_id = NEW.product_id ORDER BY id DESC LIMIT 1), 0) + NEW.qty
  OR NEW.balance_cost <> COALESCE((SELECT balance_cost FROM trd_stock_moves WHERE product_id = NEW.product_id ORDER BY id DESC LIMIT 1), 0) + NEW.cost_amount
BEGIN SELECT RAISE(ABORT, 'stock move does not continue the running balance'); END;

CREATE TRIGGER trd_documents_audit AFTER INSERT ON trd_documents
BEGIN
    INSERT INTO audit_log (action, entity, entity_id, detail)
    VALUES ('trading.document', 'trd_document', NEW.id, json_object('doc_no', NEW.doc_no, 'kind', NEW.kind, 'total', NEW.total, 'invoice_no', NEW.invoice_no));
END;
