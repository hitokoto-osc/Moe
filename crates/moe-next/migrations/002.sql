-- Restrict pruning to the heartbeat partition of one actor. SQLite adds rowid
-- as the last key in these indexes, including for same-second bursts.
CREATE INDEX command_history ON command_log(actor,action);
CREATE INDEX command_by_action ON command_log(action);
PRAGMA user_version = 2;
