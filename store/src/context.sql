CREATE INDEX messages_seq ON messages(session,first_seq) WHERE first_seq IS NOT NULL;
CREATE TABLE context_turns(
 session TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
 run TEXT NOT NULL, first_seq INTEGER NOT NULL, last_seq INTEGER,
 completed_ms INTEGER, PRIMARY KEY(session,run), UNIQUE(session,first_seq)
) WITHOUT ROWID;
CREATE TABLE context_calls(
 session TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
 run TEXT NOT NULL, call_id TEXT NOT NULL, name TEXT NOT NULL,
 proposal INTEGER NOT NULL, result INTEGER, status TEXT, decision INTEGER, target TEXT, rewritten INTEGER NOT NULL DEFAULT 0,
 PRIMARY KEY(session,run,call_id), UNIQUE(session,result)
) WITHOUT ROWID;
CREATE TABLE context_state(
 session TEXT PRIMARY KEY REFERENCES sessions(id) ON DELETE CASCADE,
 revision INTEGER NOT NULL DEFAULT 0, policy BLOB,
 cut INTEGER NOT NULL DEFAULT 0, dirty_run TEXT,
 extracted INTEGER NOT NULL DEFAULT 0, claim TEXT, claim_end INTEGER, lease_until INTEGER
) WITHOUT ROWID;
CREATE TABLE summaries(
 session TEXT PRIMARY KEY REFERENCES sessions(id) ON DELETE CASCADE,
 through INTEGER NOT NULL, body BLOB NOT NULL
) WITHOUT ROWID;
CREATE TABLE memory_host(
 actor TEXT PRIMARY KEY, epoch INTEGER NOT NULL DEFAULT 0, disabled INTEGER NOT NULL DEFAULT 0
) WITHOUT ROWID;
CREATE TABLE memory_entries(
 id TEXT PRIMARY KEY, namespace TEXT NOT NULL, key_hash TEXT NOT NULL, revision INTEGER NOT NULL,
 state TEXT NOT NULL, modified INTEGER NOT NULL, expires INTEGER, pinned INTEGER NOT NULL,
 origin_session TEXT REFERENCES sessions(id) ON DELETE SET NULL, local INTEGER NOT NULL,
 body BLOB, undo BLOB, UNIQUE(namespace,key_hash)
) WITHOUT ROWID;
CREATE INDEX memory_order ON memory_entries(namespace,state,pinned DESC,modified DESC,id);
CREATE INDEX memory_expiry ON memory_entries(namespace,state,expires);
CREATE INDEX memory_origin ON memory_entries(origin_session);
CREATE TABLE memory_terms(
 namespace TEXT NOT NULL, term TEXT NOT NULL, entry TEXT NOT NULL REFERENCES memory_entries(id) ON DELETE CASCADE,
 PRIMARY KEY(namespace,term,entry)
) WITHOUT ROWID;
CREATE INDEX memory_terms_entry ON memory_terms(entry);
CREATE TABLE memory_proposals(
 session TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE, receipt TEXT NOT NULL, digest TEXT NOT NULL,
 namespace TEXT NOT NULL, key_hash TEXT NOT NULL, state TEXT NOT NULL, body BLOB, entry TEXT, revision INTEGER,
 PRIMARY KEY(session,receipt)
) WITHOUT ROWID;
CREATE INDEX proposal_keys ON memory_proposals(namespace,key_hash,state);
CREATE INDEX proposal_queue ON memory_proposals(session,state,receipt);
CREATE TABLE memory_seen(
 session TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
 entry TEXT NOT NULL REFERENCES memory_entries(id) ON DELETE CASCADE, PRIMARY KEY(session,entry)
) WITHOUT ROWID;
CREATE INDEX memory_seen_entry ON memory_seen(entry);
CREATE TRIGGER remove_session_memory BEFORE DELETE ON sessions BEGIN
 DELETE FROM memory_entries WHERE local AND origin_session=OLD.id;
END;
PRAGMA user_version=5;
