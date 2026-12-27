CREATE TABLE pkg_epochs(scope TEXT PRIMARY KEY,generation INTEGER NOT NULL) WITHOUT ROWID;
CREATE TABLE pkg_locks(
 scope TEXT NOT NULL,alias TEXT NOT NULL,digest TEXT NOT NULL,header BLOB NOT NULL,
 quarantined INTEGER NOT NULL DEFAULT 0,
 PRIMARY KEY(scope,alias,digest)
) WITHOUT ROWID;
CREATE TABLE pkg_paths(
 scope TEXT NOT NULL,alias TEXT NOT NULL,digest TEXT NOT NULL,path TEXT NOT NULL,hash TEXT NOT NULL,
 bytes INTEGER NOT NULL,executable INTEGER NOT NULL,PRIMARY KEY(scope,alias,digest,path),
 FOREIGN KEY(scope,alias,digest) REFERENCES pkg_locks ON DELETE CASCADE
) WITHOUT ROWID;
CREATE INDEX pkg_blob_refs ON pkg_paths(hash);
CREATE TABLE pkg_chunks(
 hash TEXT NOT NULL,part INTEGER NOT NULL,data BLOB NOT NULL,PRIMARY KEY(hash,part)
) WITHOUT ROWID;
CREATE TABLE pkg_items(
 scope TEXT NOT NULL,alias TEXT NOT NULL,digest TEXT NOT NULL,key TEXT NOT NULL,
 kind TEXT NOT NULL,description TEXT NOT NULL,metadata BLOB NOT NULL,
 PRIMARY KEY(scope,alias,digest,key),
 FOREIGN KEY(scope,alias,digest) REFERENCES pkg_locks ON DELETE CASCADE
) WITHOUT ROWID;
CREATE TABLE pkg_heads(
 scope TEXT NOT NULL,alias TEXT NOT NULL,current TEXT NOT NULL,prior TEXT,pinned INTEGER NOT NULL,
 PRIMARY KEY(scope,alias),
 FOREIGN KEY(scope,alias,current) REFERENCES pkg_locks
) WITHOUT ROWID;
CREATE TABLE pkg_selected(
 scope TEXT NOT NULL,alias TEXT NOT NULL,digest TEXT NOT NULL,key TEXT NOT NULL,
 PRIMARY KEY(scope,alias,digest,key),
 FOREIGN KEY(scope,alias,digest,key) REFERENCES pkg_items ON DELETE CASCADE
) WITHOUT ROWID;
CREATE TABLE pkg_grants(
 scope TEXT NOT NULL,alias TEXT NOT NULL,digest TEXT NOT NULL,key TEXT NOT NULL,body BLOB NOT NULL,visibility INTEGER NOT NULL,
 PRIMARY KEY(scope,alias,key),
 FOREIGN KEY(scope,alias,digest,key) REFERENCES pkg_selected ON DELETE CASCADE
) WITHOUT ROWID;
CREATE INDEX pkg_visible ON pkg_grants(scope,visibility,alias,key);
CREATE TABLE pkg_user(
 scope TEXT NOT NULL,alias TEXT NOT NULL,key TEXT NOT NULL,body BLOB NOT NULL,
 PRIMARY KEY(scope,alias,key)
) WITHOUT ROWID;
PRAGMA user_version=7;
