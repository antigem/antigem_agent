CREATE TABLE sessions(
 id TEXT PRIMARY KEY, actor TEXT NOT NULL, binding BLOB NOT NULL,
 generation INTEGER NOT NULL, seq INTEGER NOT NULL DEFAULT 0,
 phase TEXT NOT NULL DEFAULT 'idle', run TEXT, turn TEXT, active_effect TEXT,
 ready BLOB, completed INTEGER NOT NULL DEFAULT 0, source TEXT,
 CHECK(generation>0 AND seq>=0)
) WITHOUT ROWID;
CREATE INDEX sessions_actor ON sessions(actor,id);
CREATE TABLE events(
 session TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE, seq INTEGER NOT NULL,
 body BLOB NOT NULL CHECK(length(body)<=262144), PRIMARY KEY(session,seq)
) WITHOUT ROWID;
CREATE TABLE commands(
 session TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
 actor TEXT NOT NULL,id TEXT NOT NULL,command BLOB NOT NULL,receipt BLOB NOT NULL,
 PRIMARY KEY(session,actor,id)
) WITHOUT ROWID;
CREATE TABLE queue(
 position INTEGER PRIMARY KEY,session TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
 actor TEXT NOT NULL,id TEXT NOT NULL,command BLOB NOT NULL,
 UNIQUE(session,actor,id)
);
CREATE INDEX queue_order ON queue(session,position);
CREATE TABLE messages(
 session TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,position INTEGER NOT NULL,
 role TEXT NOT NULL,preview TEXT NOT NULL,bytes INTEGER NOT NULL,artifact TEXT,
 first_seq INTEGER,last_seq INTEGER,PRIMARY KEY(session,position)
) WITHOUT ROWID;
CREATE TABLE resolutions(
 session TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,seq INTEGER NOT NULL,
 actor TEXT NOT NULL,decision TEXT NOT NULL,PRIMARY KEY(session,seq)
) WITHOUT ROWID;
PRAGMA user_version=1;
