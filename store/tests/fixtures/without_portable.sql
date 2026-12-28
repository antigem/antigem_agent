-- Disposable migration fixtures only.
DROP TRIGGER portable_cut;
DROP TRIGGER portable_first_cut;
DROP TRIGGER portable_hold;
DROP TRIGGER portable_append;
DROP TRIGGER portable_queue;
DROP VIEW portable_busy;
DROP TABLE portable_payloads;
DROP TABLE portable_moves;
DROP TABLE portable_seen;
DROP TABLE portable_turns;
DROP TABLE portable_routes;
DROP TABLE portable_threads;
DROP TABLE portable_retired;
PRAGMA user_version=10;
