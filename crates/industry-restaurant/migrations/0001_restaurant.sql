-- 餐飲業模組資料表（前綴 rst_）。數量以千分之一為單位（1.5 公斤 = 1500）。

CREATE TABLE rst_ingredients (
    id         INTEGER PRIMARY KEY,
    code       TEXT NOT NULL UNIQUE,
    name       TEXT NOT NULL,
    unit       TEXT NOT NULL DEFAULT '公斤',
    is_active  INTEGER NOT NULL DEFAULT 1 CHECK (is_active IN (0,1))
);

-- 菜單品項，price 為含稅售價
CREATE TABLE rst_menu_items (
    id         INTEGER PRIMARY KEY,
    code       TEXT NOT NULL UNIQUE,
    name       TEXT NOT NULL,
    category   TEXT NOT NULL DEFAULT '',
    price      INTEGER NOT NULL CHECK (price >= 0),
    is_active  INTEGER NOT NULL DEFAULT 1 CHECK (is_active IN (0,1))
);

-- 食譜：每份用量
CREATE TABLE rst_recipes (
    menu_item_id   INTEGER NOT NULL REFERENCES rst_menu_items(id),
    ingredient_id  INTEGER NOT NULL REFERENCES rst_ingredients(id),
    qty            INTEGER NOT NULL CHECK (qty > 0),
    PRIMARY KEY (menu_item_id, ingredient_id)
);

-- 付款方式，account_role 為收款科目的科目角色
CREATE TABLE rst_payment_methods (
    code          TEXT PRIMARY KEY,
    name          TEXT NOT NULL,
    account_role  TEXT NOT NULL,
    sort          INTEGER NOT NULL DEFAULT 0
);
INSERT INTO rst_payment_methods (code, name, account_role, sort) VALUES
    ('cash', '現金', 'cash', 1),
    ('card', '信用卡', 'rst_card', 2),
    ('mobile', '行動支付', 'rst_mobile', 3),
    ('delivery', '外送平台', 'rst_delivery', 4);

CREATE TABLE rst_purchases (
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

CREATE TABLE rst_purchase_lines (
    purchase_id    INTEGER NOT NULL REFERENCES rst_purchases(id),
    line_no        INTEGER NOT NULL,
    ingredient_id  INTEGER NOT NULL REFERENCES rst_ingredients(id),
    qty            INTEGER NOT NULL CHECK (qty > 0),
    amount         INTEGER NOT NULL CHECK (amount >= 0),
    PRIMARY KEY (purchase_id, line_no)
);

-- 日結營收（一天可以有多筆，例如分班）
CREATE TABLE rst_daily_sales (
    id             INTEGER PRIMARY KEY,
    doc_no         TEXT NOT NULL UNIQUE,
    sale_date      TEXT NOT NULL CHECK (date(sale_date) = sale_date),
    gross          INTEGER NOT NULL CHECK (gross > 0),
    net            INTEGER NOT NULL,
    tax            INTEGER NOT NULL CHECK (tax >= 0),
    cost_total     INTEGER NOT NULL DEFAULT 0,
    invoice_from   TEXT,
    invoice_to     TEXT,
    invoice_count  INTEGER NOT NULL DEFAULT 0,
    entry_id       INTEGER NOT NULL REFERENCES journal_entries(id),
    cost_entry_id  INTEGER REFERENCES journal_entries(id),
    memo           TEXT NOT NULL DEFAULT '',
    CHECK (gross = net + tax)
);

CREATE TABLE rst_daily_sale_items (
    sale_id       INTEGER NOT NULL REFERENCES rst_daily_sales(id),
    menu_item_id  INTEGER NOT NULL REFERENCES rst_menu_items(id),
    qty           INTEGER NOT NULL CHECK (qty > 0),
    amount        INTEGER NOT NULL CHECK (amount >= 0),
    cost          INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (sale_id, menu_item_id)
);

CREATE TABLE rst_daily_sale_payments (
    sale_id      INTEGER NOT NULL REFERENCES rst_daily_sales(id),
    method_code  TEXT NOT NULL REFERENCES rst_payment_methods(code),
    amount       INTEGER NOT NULL CHECK (amount > 0),
    PRIMARY KEY (sale_id, method_code)
);

-- 盤點
CREATE TABLE rst_counts (
    id          INTEGER PRIMARY KEY,
    doc_no      TEXT NOT NULL UNIQUE,
    count_date  TEXT NOT NULL CHECK (date(count_date) = count_date),
    variance    INTEGER NOT NULL,
    entry_id    INTEGER REFERENCES journal_entries(id)
);

-- 刷卡、行動支付、外送平台撥款
CREATE TABLE rst_settlements (
    id            INTEGER PRIMARY KEY,
    settle_date   TEXT NOT NULL CHECK (date(settle_date) = settle_date),
    method_code   TEXT NOT NULL REFERENCES rst_payment_methods(code),
    gross         INTEGER NOT NULL CHECK (gross > 0),
    fee           INTEGER NOT NULL CHECK (fee >= 0 AND fee <= gross),
    entry_id      INTEGER NOT NULL REFERENCES journal_entries(id)
);

-- 食材庫存異動（移動加權平均）。qty、cost_amount 有正負號；balance_* 為異動後結存，
-- 依食譜扣料時允許暫時為負（實際用量多於帳上），盤點時調整回實際數量。
CREATE TABLE rst_stock_moves (
    id             INTEGER PRIMARY KEY,
    ingredient_id  INTEGER NOT NULL REFERENCES rst_ingredients(id),
    move_date      TEXT NOT NULL,
    kind           TEXT NOT NULL CHECK (kind IN ('opening','purchase','consume','count')),
    ref_no         TEXT NOT NULL,
    qty            INTEGER NOT NULL CHECK (qty <> 0 OR kind = 'count'),
    cost_amount    INTEGER NOT NULL,
    balance_qty    INTEGER NOT NULL,
    balance_cost   INTEGER NOT NULL,
    CHECK (balance_qty <> 0 OR balance_cost = 0)
);
CREATE INDEX rst_stock_moves_ingredient ON rst_stock_moves(ingredient_id, id);

CREATE TRIGGER rst_moves_chain BEFORE INSERT ON rst_stock_moves
WHEN NEW.balance_qty <> COALESCE((SELECT balance_qty FROM rst_stock_moves WHERE ingredient_id = NEW.ingredient_id ORDER BY id DESC LIMIT 1), 0) + NEW.qty
  OR NEW.balance_cost <> COALESCE((SELECT balance_cost FROM rst_stock_moves WHERE ingredient_id = NEW.ingredient_id ORDER BY id DESC LIMIT 1), 0) + NEW.cost_amount
BEGIN SELECT RAISE(ABORT, 'stock move does not continue the running balance'); END;

CREATE TRIGGER rst_moves_immutable BEFORE UPDATE ON rst_stock_moves BEGIN SELECT RAISE(ABORT, 'stock move is immutable'); END;
CREATE TRIGGER rst_moves_no_delete BEFORE DELETE ON rst_stock_moves BEGIN SELECT RAISE(ABORT, 'stock move cannot be deleted'); END;
CREATE TRIGGER rst_purchases_immutable BEFORE UPDATE ON rst_purchases BEGIN SELECT RAISE(ABORT, 'purchase is immutable'); END;
CREATE TRIGGER rst_purchases_no_delete BEFORE DELETE ON rst_purchases BEGIN SELECT RAISE(ABORT, 'purchase cannot be deleted'); END;
CREATE TRIGGER rst_sales_immutable BEFORE UPDATE ON rst_daily_sales BEGIN SELECT RAISE(ABORT, 'daily sale is immutable'); END;
CREATE TRIGGER rst_sales_no_delete BEFORE DELETE ON rst_daily_sales BEGIN SELECT RAISE(ABORT, 'daily sale cannot be deleted'); END;
CREATE TRIGGER rst_sale_items_immutable BEFORE UPDATE ON rst_daily_sale_items BEGIN SELECT RAISE(ABORT, 'daily sale is immutable'); END;
CREATE TRIGGER rst_sale_payments_immutable BEFORE UPDATE ON rst_daily_sale_payments BEGIN SELECT RAISE(ABORT, 'daily sale is immutable'); END;
CREATE TRIGGER rst_settlements_immutable BEFORE UPDATE ON rst_settlements BEGIN SELECT RAISE(ABORT, 'settlement is immutable'); END;

CREATE TRIGGER rst_sales_audit AFTER INSERT ON rst_daily_sales
BEGIN
    INSERT INTO audit_log (action, entity, entity_id, detail)
    VALUES ('restaurant.daily_sale', 'rst_daily_sale', NEW.id, json_object('doc_no', NEW.doc_no, 'gross', NEW.gross));
END;
CREATE TRIGGER rst_purchases_audit AFTER INSERT ON rst_purchases
BEGIN
    INSERT INTO audit_log (action, entity, entity_id, detail)
    VALUES ('restaurant.purchase', 'rst_purchase', NEW.id, json_object('doc_no', NEW.doc_no, 'total', NEW.total));
END;
