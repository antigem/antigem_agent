CREATE TABLE agent_roots(
 id TEXT PRIMARY KEY, actor TEXT NOT NULL, body BLOB NOT NULL,
 cursor INTEGER NOT NULL DEFAULT 0
) WITHOUT ROWID;
CREATE TABLE agent_nodes(
 root TEXT NOT NULL REFERENCES agent_roots ON DELETE CASCADE,
 id TEXT NOT NULL, parent TEXT, deadline INTEGER NOT NULL, state TEXT NOT NULL, body BLOB NOT NULL,
 task BLOB, result BLOB, UNIQUE(root,id)
);
CREATE UNIQUE INDEX agent_child_session ON agent_nodes(id);
CREATE INDEX agent_schedule ON agent_nodes(root,state,deadline);
CREATE INDEX agent_siblings ON agent_nodes(root,parent);
CREATE TABLE agent_events(
 root TEXT NOT NULL REFERENCES agent_roots ON DELETE CASCADE,
 seq INTEGER NOT NULL, body BLOB NOT NULL, PRIMARY KEY(root,seq)
) WITHOUT ROWID;
CREATE TABLE agent_ops(
 root TEXT NOT NULL REFERENCES agent_roots ON DELETE CASCADE,
 scope TEXT NOT NULL, nonce TEXT NOT NULL, digest TEXT NOT NULL,
 receipt BLOB NOT NULL, PRIMARY KEY(root,scope,nonce)
) WITHOUT ROWID;
CREATE TABLE agent_mail(
 root TEXT NOT NULL, child TEXT NOT NULL, body BLOB NOT NULL,
 FOREIGN KEY(root,child) REFERENCES agent_nodes(root,id) ON DELETE CASCADE
);
CREATE INDEX agent_inbox ON agent_mail(root,child);
CREATE TABLE agent_rates(
 bucket TEXT PRIMARY KEY, until_ms INTEGER NOT NULL
) WITHOUT ROWID;
CREATE TABLE agent_controls(actor TEXT PRIMARY KEY, blocked INTEGER NOT NULL) WITHOUT ROWID;
PRAGMA user_version=8;
