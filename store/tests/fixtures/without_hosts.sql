-- Disposable migration fixtures only.
DROP TRIGGER host_conflict;
DROP TABLE host_versions;
DROP TABLE host_views;
DROP TABLE host_calls;
DROP TABLE host_channels;
DROP TABLE host_services;
DROP TABLE host_retired;
PRAGMA user_version=11;
