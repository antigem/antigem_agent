-- A queue or native session has one execution tree, including across rekeys.
CREATE TABLE native_claims(
 identity TEXT PRIMARY KEY,
 root TEXT NOT NULL REFERENCES agent_roots(id) ON DELETE CASCADE,
 owner TEXT NOT NULL
) WITHOUT ROWID;
CREATE INDEX native_claims_root ON native_claims(root);
PRAGMA user_version=10;
