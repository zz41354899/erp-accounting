-- 製造業模組資料表（前綴 mfg_）。數量以千分之一為單位（1.5 公斤 = 1500）。
-- 成本制度：分批（工單）成本，原料移動加權平均，直接人工與製造費用依工時以預定分攤率計入在製品。

CREATE TABLE mfg_items (
    id          INTEGER PRIMARY KEY,
    code        TEXT NOT NULL UNIQUE,
    name        TEXT NOT NULL,
    kind        TEXT NOT NULL CHECK (kind IN ('material','finished')),
    unit        TEXT NOT NULL DEFAULT '個',
    -- 未稅售價（製成品）
    sale_price  INTEGER NOT NULL DEFAULT 0 CHECK (sale_price >= 0),
    -- 每單位標準工時（千分之一小時）
    std_hours   INTEGER NOT NULL DEFAULT 0 CHECK (std_hours >= 0),
    is_active   INTEGER NOT NULL DEFAULT 1 CHECK (is_active IN (0,1))
);

-- 物料清單：每 1 單位製成品的原料用量
CREATE TABLE mfg_bom (
    product_id   INTEGER NOT NULL REFERENCES mfg_items(id),
    material_id  INTEGER NOT NULL REFERENCES mfg_items(id),
    qty          INTEGER NOT NULL CHECK (qty > 0),
    PRIMARY KEY (product_id, material_id),
    CHECK (product_id <> material_id)
);

CREATE TABLE mfg_purchases (
    id               INTEGER PRIMARY KEY,
    doc_no           TEXT NOT NULL UNIQUE,
    doc_date         TEXT NOT NULL CHECK (date(doc_date) = doc_date),
    counterparty_id  INTEGER REFERENCES counterparties(id),
    payment          TEXT NOT NULL CHECK (payment IN ('cash','credit')),
    invoice_no       TEXT CHECK (invoice_no IS NULL OR invoice_no GLOB '[A-Z][A-Z][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9]'),
    net              INTEGER NOT NULL CHECK (net > 0),
    tax              INTEGER NOT NULL CHECK (tax >= 0),
    deductible       INTEGER NOT NULL CHECK (deductible IN (0,1)),
    total            INTEGER NOT NULL CHECK (total = net + tax),
    entry_id         INTEGER NOT NULL REFERENCES journal_entries(id),
    arap_doc_no      TEXT,
    memo             TEXT NOT NULL DEFAULT ''
);
CREATE TABLE mfg_purchase_lines (
    purchase_id  INTEGER NOT NULL REFERENCES mfg_purchases(id),
    line_no      INTEGER NOT NULL,
    item_id      INTEGER NOT NULL REFERENCES mfg_items(id),
    qty          INTEGER NOT NULL CHECK (qty > 0),
    amount       INTEGER NOT NULL CHECK (amount >= 0),
    PRIMARY KEY (purchase_id, line_no)
);

CREATE TABLE mfg_sales (
    id               INTEGER PRIMARY KEY,
    doc_no           TEXT NOT NULL UNIQUE,
    doc_date         TEXT NOT NULL CHECK (date(doc_date) = doc_date),
    counterparty_id  INTEGER REFERENCES counterparties(id),
    payment          TEXT NOT NULL CHECK (payment IN ('cash','credit')),
    invoice_no       TEXT CHECK (invoice_no IS NULL OR invoice_no GLOB '[A-Z][A-Z][0-9][0-9][0-9][0-9][0-9][0-9][0-9][0-9]'),
    net              INTEGER NOT NULL CHECK (net > 0),
    tax              INTEGER NOT NULL CHECK (tax >= 0),
    total            INTEGER NOT NULL CHECK (total = net + tax),
    cost_total       INTEGER NOT NULL,
    entry_id         INTEGER NOT NULL REFERENCES journal_entries(id),
    cost_entry_id    INTEGER REFERENCES journal_entries(id),
    arap_doc_no      TEXT,
    memo             TEXT NOT NULL DEFAULT ''
);
CREATE UNIQUE INDEX mfg_sales_invoice ON mfg_sales(invoice_no) WHERE invoice_no IS NOT NULL;
CREATE TABLE mfg_sale_lines (
    sale_id      INTEGER NOT NULL REFERENCES mfg_sales(id),
    line_no      INTEGER NOT NULL,
    item_id      INTEGER NOT NULL REFERENCES mfg_items(id),
    qty          INTEGER NOT NULL CHECK (qty > 0),
    unit_price   INTEGER NOT NULL CHECK (unit_price >= 0),
    amount       INTEGER NOT NULL,
    cost         INTEGER NOT NULL,
    PRIMARY KEY (sale_id, line_no)
);

-- 工單：開立後可領料、報工，完工入庫時結案（status 只能由 open 改為 closed）
CREATE TABLE mfg_work_orders (
    id            INTEGER PRIMARY KEY,
    wo_no         TEXT NOT NULL UNIQUE,
    product_id    INTEGER NOT NULL REFERENCES mfg_items(id),
    planned_qty   INTEGER NOT NULL CHECK (planned_qty > 0),
    open_date     TEXT NOT NULL CHECK (date(open_date) = open_date),
    status        TEXT NOT NULL DEFAULT 'open' CHECK (status IN ('open','closed')),
    closed_date   TEXT,
    good_qty      INTEGER,
    scrap_qty     INTEGER,
    entry_id      INTEGER REFERENCES journal_entries(id),
    memo          TEXT NOT NULL DEFAULT ''
);

-- 工單成本事件：領料（material）、報工（labor，同時分攤製造費用）、完工轉出（complete，負數）
CREATE TABLE mfg_wo_costs (
    id            INTEGER PRIMARY KEY,
    wo_id         INTEGER NOT NULL REFERENCES mfg_work_orders(id),
    event_date    TEXT NOT NULL CHECK (date(event_date) = event_date),
    kind          TEXT NOT NULL CHECK (kind IN ('material','labor','complete')),
    ref_no        TEXT NOT NULL,
    hours         INTEGER NOT NULL DEFAULT 0,
    material      INTEGER NOT NULL DEFAULT 0,
    labor         INTEGER NOT NULL DEFAULT 0,
    overhead      INTEGER NOT NULL DEFAULT 0,
    entry_id      INTEGER REFERENCES journal_entries(id),
    memo          TEXT NOT NULL DEFAULT ''
);
CREATE INDEX mfg_wo_costs_wo ON mfg_wo_costs(wo_id);

CREATE TABLE mfg_issue_lines (
    cost_id   INTEGER NOT NULL REFERENCES mfg_wo_costs(id),
    item_id   INTEGER NOT NULL REFERENCES mfg_items(id),
    qty       INTEGER NOT NULL CHECK (qty > 0),
    cost      INTEGER NOT NULL,
    PRIMARY KEY (cost_id, item_id)
);

CREATE TABLE mfg_counts (
    id          INTEGER PRIMARY KEY,
    doc_no      TEXT NOT NULL UNIQUE,
    count_date  TEXT NOT NULL CHECK (date(count_date) = count_date),
    variance    INTEGER NOT NULL,
    entry_id    INTEGER REFERENCES journal_entries(id)
);

-- 庫存異動（移動加權平均），不允許負庫存
CREATE TABLE mfg_stock_moves (
    id            INTEGER PRIMARY KEY,
    item_id       INTEGER NOT NULL REFERENCES mfg_items(id),
    move_date     TEXT NOT NULL,
    kind          TEXT NOT NULL CHECK (kind IN ('opening','purchase','issue','complete','sale','count')),
    ref_no        TEXT NOT NULL,
    qty           INTEGER NOT NULL,
    cost_amount   INTEGER NOT NULL,
    balance_qty   INTEGER NOT NULL CHECK (balance_qty >= 0),
    balance_cost  INTEGER NOT NULL CHECK (balance_cost >= 0),
    CHECK (balance_qty > 0 OR balance_cost = 0)
);
CREATE INDEX mfg_stock_moves_item ON mfg_stock_moves(item_id, id);

CREATE TRIGGER mfg_moves_chain BEFORE INSERT ON mfg_stock_moves
WHEN NEW.balance_qty <> COALESCE((SELECT balance_qty FROM mfg_stock_moves WHERE item_id = NEW.item_id ORDER BY id DESC LIMIT 1), 0) + NEW.qty
  OR NEW.balance_cost <> COALESCE((SELECT balance_cost FROM mfg_stock_moves WHERE item_id = NEW.item_id ORDER BY id DESC LIMIT 1), 0) + NEW.cost_amount
BEGIN SELECT RAISE(ABORT, 'stock move does not continue the running balance'); END;

CREATE TRIGGER mfg_moves_immutable BEFORE UPDATE ON mfg_stock_moves BEGIN SELECT RAISE(ABORT, 'stock move is immutable'); END;
CREATE TRIGGER mfg_moves_no_delete BEFORE DELETE ON mfg_stock_moves BEGIN SELECT RAISE(ABORT, 'stock move cannot be deleted'); END;
CREATE TRIGGER mfg_purchases_immutable BEFORE UPDATE ON mfg_purchases BEGIN SELECT RAISE(ABORT, 'purchase is immutable'); END;
CREATE TRIGGER mfg_purchases_no_delete BEFORE DELETE ON mfg_purchases BEGIN SELECT RAISE(ABORT, 'purchase cannot be deleted'); END;
CREATE TRIGGER mfg_sales_immutable BEFORE UPDATE ON mfg_sales BEGIN SELECT RAISE(ABORT, 'sale is immutable'); END;
CREATE TRIGGER mfg_sales_no_delete BEFORE DELETE ON mfg_sales BEGIN SELECT RAISE(ABORT, 'sale cannot be deleted'); END;
CREATE TRIGGER mfg_costs_immutable BEFORE UPDATE ON mfg_wo_costs BEGIN SELECT RAISE(ABORT, 'work order cost is immutable'); END;
CREATE TRIGGER mfg_costs_no_delete BEFORE DELETE ON mfg_wo_costs BEGIN SELECT RAISE(ABORT, 'work order cost cannot be deleted'); END;
CREATE TRIGGER mfg_wo_no_delete BEFORE DELETE ON mfg_work_orders BEGIN SELECT RAISE(ABORT, 'work order cannot be deleted'); END;
CREATE TRIGGER mfg_wo_close_only BEFORE UPDATE ON mfg_work_orders
WHEN OLD.status <> 'open' OR NEW.status <> 'closed' OR NEW.wo_no <> OLD.wo_no OR NEW.product_id <> OLD.product_id
  OR NEW.planned_qty <> OLD.planned_qty OR NEW.open_date <> OLD.open_date
BEGIN SELECT RAISE(ABORT, 'work order can only be closed once'); END;
CREATE TRIGGER mfg_wo_cost_open BEFORE INSERT ON mfg_wo_costs
WHEN (SELECT status FROM mfg_work_orders WHERE id = NEW.wo_id) <> 'open'
BEGIN SELECT RAISE(ABORT, 'work order is closed'); END;

CREATE TRIGGER mfg_wo_audit AFTER INSERT ON mfg_work_orders
BEGIN
    INSERT INTO audit_log (action, entity, entity_id, detail)
    VALUES ('manufacturing.work_order', 'mfg_work_order', NEW.id, json_object('wo_no', NEW.wo_no));
END;
CREATE TRIGGER mfg_wo_close_audit AFTER UPDATE ON mfg_work_orders
BEGIN
    INSERT INTO audit_log (action, entity, entity_id, detail)
    VALUES ('manufacturing.work_order.close', 'mfg_work_order', NEW.id, json_object('wo_no', NEW.wo_no, 'good_qty', NEW.good_qty));
END;
CREATE TRIGGER mfg_sales_audit AFTER INSERT ON mfg_sales
BEGIN
    INSERT INTO audit_log (action, entity, entity_id, detail)
    VALUES ('manufacturing.sale', 'mfg_sale', NEW.id, json_object('doc_no', NEW.doc_no, 'total', NEW.total));
END;
CREATE TRIGGER mfg_purchases_audit AFTER INSERT ON mfg_purchases
BEGIN
    INSERT INTO audit_log (action, entity, entity_id, detail)
    VALUES ('manufacturing.purchase', 'mfg_purchase', NEW.id, json_object('doc_no', NEW.doc_no, 'total', NEW.total));
END;
