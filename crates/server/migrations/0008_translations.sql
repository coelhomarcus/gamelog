-- Descriptions put into Brazilian Portuguese, so the same text is never sent to the translator
-- twice. A description that changes is another text, translated again only when asked.
-- Looked up by the hash of the text, because an index on long text itself would not fit.
CREATE TABLE translations (
    source_md5 TEXT PRIMARY KEY,
    source TEXT NOT NULL,
    translated TEXT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
