-- A thread is an overlay, never the owner of a native transcript.
-- Retire only a digest to prevent a late handle acquiring a replacement thread.
CREATE TABLE portable_retired(digest TEXT PRIMARY KEY) WITHOUT ROWID;
CREATE TABLE portable_threads(
 id TEXT PRIMARY KEY, actor TEXT NOT NULL, active TEXT NOT NULL,
 revision INTEGER NOT NULL DEFAULT 1, tip INTEGER NOT NULL DEFAULT 0,
 frozen INTEGER NOT NULL DEFAULT 0, pending TEXT
) WITHOUT ROWID;
CREATE INDEX portable_owner ON portable_threads(actor,id);
CREATE TABLE portable_routes(
 session TEXT PRIMARY KEY REFERENCES sessions ON DELETE RESTRICT,
 thread TEXT NOT NULL REFERENCES portable_threads ON DELETE CASCADE,
 identity TEXT NOT NULL UNIQUE, native BLOB NOT NULL, cursor INTEGER NOT NULL DEFAULT 0,
 boundary INTEGER NOT NULL DEFAULT 0, last_source INTEGER NOT NULL DEFAULT 0,
 valid INTEGER NOT NULL DEFAULT 1, provisional INTEGER NOT NULL
) WITHOUT ROWID;
CREATE INDEX portable_binding ON portable_routes(thread,session);
CREATE TABLE portable_turns(
 thread TEXT NOT NULL REFERENCES portable_threads ON DELETE CASCADE,
 seq INTEGER NOT NULL, session TEXT NOT NULL, nonce TEXT NOT NULL,
 priority INTEGER NOT NULL, eligible_through INTEGER NOT NULL, body BLOB NOT NULL,
 PRIMARY KEY(thread,seq), UNIQUE(thread,session,nonce)
) WITHOUT ROWID;
CREATE INDEX portable_priority ON portable_turns(thread,priority,seq DESC);
-- Only receipts for foreign history are sparse. Origin turns are implicit.
CREATE TABLE portable_seen(
 session TEXT NOT NULL REFERENCES portable_routes ON DELETE CASCADE,
 seq INTEGER NOT NULL, PRIMARY KEY(session,seq)
) WITHOUT ROWID;
CREATE TABLE portable_moves(
 thread TEXT NOT NULL REFERENCES portable_threads ON DELETE CASCADE,
 nonce TEXT NOT NULL, revision INTEGER NOT NULL, target TEXT NOT NULL,
 stage TEXT NOT NULL, stamp TEXT NOT NULL, manifest BLOB NOT NULL,
 proof TEXT, result_hash TEXT, prompt TEXT, PRIMARY KEY(thread,nonce),
 UNIQUE(thread,revision), UNIQUE(thread,target,proof)
) WITHOUT ROWID;
CREATE TABLE portable_payloads(
 thread TEXT NOT NULL, nonce TEXT NOT NULL, revision INTEGER NOT NULL, body BLOB NOT NULL,
 PRIMARY KEY(thread,nonce), FOREIGN KEY(thread,nonce) REFERENCES portable_moves ON DELETE CASCADE
) WITHOUT ROWID;
CREATE INDEX portable_recent ON portable_payloads(thread,revision);
-- Disallow a second writer during a dispatched (possibly uncertain) turn.
CREATE VIEW portable_busy AS
 SELECT r.session FROM portable_threads t JOIN portable_routes r ON r.thread=t.id
 JOIN portable_moves m ON m.thread=t.id AND m.nonce=t.pending
 WHERE m.stage='dispatched' AND (r.session=t.active OR r.session=m.target);
CREATE TRIGGER portable_hold BEFORE UPDATE OF generation,seq,phase ON sessions
 WHEN EXISTS(SELECT 1 FROM portable_busy WHERE session=OLD.id)
 BEGIN SELECT RAISE(ABORT,'handoff in flight'); END;
CREATE TRIGGER portable_append BEFORE INSERT ON messages
 WHEN EXISTS(SELECT 1 FROM portable_busy WHERE session=NEW.session)
 BEGIN SELECT RAISE(ABORT,'handoff in flight'); END;
CREATE TRIGGER portable_queue BEFORE INSERT ON queue
 WHEN EXISTS(SELECT 1 FROM portable_busy WHERE session=NEW.session)
 BEGIN SELECT RAISE(ABORT,'handoff in flight'); END;
CREATE TRIGGER portable_cut AFTER UPDATE OF cut ON context_state WHEN NEW.cut>OLD.cut
 BEGIN DELETE FROM portable_payloads WHERE thread=(SELECT thread FROM portable_routes WHERE session=NEW.session); END;
CREATE TRIGGER portable_first_cut AFTER INSERT ON context_state WHEN NEW.cut>0
 BEGIN DELETE FROM portable_payloads WHERE thread=(SELECT thread FROM portable_routes WHERE session=NEW.session); END;
PRAGMA user_version=11;
