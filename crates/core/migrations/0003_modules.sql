-- 產業模組自己的資料表 migration 紀錄
CREATE TABLE module_migrations (
    module      TEXT NOT NULL,
    version     INTEGER NOT NULL,
    applied_at  TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')),
    PRIMARY KEY (module, version)
);

-- 沖帳種類：收付款或折讓退回
ALTER TABLE ar_ap_settlements ADD COLUMN kind TEXT NOT NULL DEFAULT 'payment' CHECK (kind IN ('payment','credit_note'));

INSERT OR IGNORE INTO settings (key, value) VALUES ('tax_registration_no', '');
