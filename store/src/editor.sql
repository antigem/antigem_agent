CREATE TABLE editor_sessions(
 session TEXT PRIMARY KEY REFERENCES sessions ON DELETE CASCADE,
 scope TEXT NOT NULL, revision INTEGER NOT NULL, body BLOB NOT NULL
) WITHOUT ROWID;
CREATE INDEX editor_list ON editor_sessions(scope,session);
CREATE TABLE editor_details(
 session TEXT NOT NULL REFERENCES editor_sessions ON DELETE CASCADE,
 seq INTEGER NOT NULL, body BLOB NOT NULL, PRIMARY KEY(session,seq),
 FOREIGN KEY(session,seq) REFERENCES events ON DELETE CASCADE
) WITHOUT ROWID;
PRAGMA user_version=9;
