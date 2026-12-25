CREATE TABLE migrations(version INTEGER PRIMARY KEY, applied INTEGER NOT NULL DEFAULT(unixepoch()));
CREATE TABLE tasks(
 id INTEGER PRIMARY KEY CHECK(id>0),
 source TEXT, destination TEXT NOT NULL,
 state TEXT NOT NULL CHECK(state IN ('Pending','Running','Paused','Failed','UrlRequired','Finalizing','Completed','Cancelled','Deleting')),
 part TEXT, resource BLOB, etag TEXT, modified TEXT, total INTEGER CHECK(total>=0),
 digest BLOB CHECK(length(digest)=32)
) STRICT;
CREATE TABLE settings(
 task INTEGER PRIMARY KEY REFERENCES tasks(id), config TEXT NOT NULL, redirects INTEGER NOT NULL,
 expected BLOB CHECK(length(expected)=32)
) STRICT;
CREATE TABLE checkpoints(
 task INTEGER PRIMARY KEY REFERENCES tasks(id), written INTEGER NOT NULL CHECK(written>=0),
 generation INTEGER NOT NULL, saved INTEGER NOT NULL DEFAULT(unixepoch())
) STRICT;
CREATE TABLE segments(
 task INTEGER NOT NULL REFERENCES tasks(id), start INTEGER NOT NULL, stop INTEGER NOT NULL,
 cursor INTEGER NOT NULL, digest BLOB NOT NULL CHECK(length(digest)=32),
 PRIMARY KEY(task,start), CHECK(start>=0 AND start<stop AND cursor BETWEEN start AND stop)
) STRICT;
CREATE TABLE history(
 seq INTEGER PRIMARY KEY, task INTEGER NOT NULL REFERENCES tasks(id), state TEXT NOT NULL,
 recorded INTEGER NOT NULL DEFAULT(unixepoch())
) STRICT;
CREATE TRIGGER created AFTER INSERT ON tasks BEGIN
 INSERT INTO history(task,state) VALUES(NEW.id,NEW.state);
END;
CREATE TRIGGER changed AFTER UPDATE OF state ON tasks WHEN OLD.state<>NEW.state BEGIN
 INSERT INTO history(task,state) VALUES(NEW.id,NEW.state);
END;
INSERT INTO migrations(version) VALUES(1);
PRAGMA user_version=1;
