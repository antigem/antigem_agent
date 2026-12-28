-- The execution host owns these tables. No live database crosses a link.
CREATE TABLE host_retired(digest TEXT PRIMARY KEY) WITHOUT ROWID;
CREATE TABLE host_services(
 session TEXT PRIMARY KEY REFERENCES sessions ON DELETE RESTRICT,
 revision INTEGER NOT NULL, fingerprint TEXT NOT NULL, disabled BLOB NOT NULL,
 identity TEXT NOT NULL, profile_revision INTEGER NOT NULL
) WITHOUT ROWID;
CREATE TABLE host_channels(
 session TEXT NOT NULL REFERENCES host_services ON DELETE CASCADE,
 installation TEXT NOT NULL, profile TEXT NOT NULL, pin INTEGER NOT NULL, generation INTEGER NOT NULL,
 PRIMARY KEY(session,installation,profile)
) WITHOUT ROWID;
CREATE TABLE host_calls(
 session TEXT NOT NULL REFERENCES host_services ON DELETE CASCADE,
 origin TEXT NOT NULL, nonce TEXT NOT NULL, digest TEXT NOT NULL, capability TEXT NOT NULL,
 owner INTEGER NOT NULL, scope TEXT NOT NULL, stage TEXT NOT NULL, decision TEXT NOT NULL, pin INTEGER NOT NULL,
 PRIMARY KEY(session,origin,nonce)
) WITHOUT ROWID;
CREATE INDEX host_outstanding ON host_calls(session,stage);
CREATE TRIGGER host_conflict BEFORE INSERT ON host_calls
 WHEN EXISTS(SELECT 1 FROM portable_busy WHERE session=NEW.session)
 BEGIN SELECT RAISE(ABORT,'handoff in flight'); END;
-- Viewer-side routing contains only verified references, cursors and digests.
-- A new endpoint gets its own history even if display labels or IDs coincide.
CREATE TABLE host_views(
 actor TEXT NOT NULL, viewer TEXT NOT NULL, chat TEXT NOT NULL, current INTEGER NOT NULL,
 pending TEXT, PRIMARY KEY(actor,viewer,chat)
) WITHOUT ROWID;
CREATE TABLE host_versions(
 actor TEXT NOT NULL, viewer TEXT NOT NULL, chat TEXT NOT NULL, version INTEGER NOT NULL,
 endpoint BLOB NOT NULL, generation INTEGER NOT NULL DEFAULT 0, connected INTEGER NOT NULL DEFAULT 0, cursor INTEGER NOT NULL DEFAULT 0, last_page TEXT,
 PRIMARY KEY(actor,viewer,chat,version),
 FOREIGN KEY(actor,viewer,chat) REFERENCES host_views ON DELETE CASCADE
) WITHOUT ROWID;
PRAGMA user_version=12;
