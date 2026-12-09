-- 期初庫存單：is_opening = 1 的單據不列入營業稅申報
ALTER TABLE trd_documents ADD COLUMN is_opening INTEGER NOT NULL DEFAULT 0 CHECK (is_opening IN (0, 1));
