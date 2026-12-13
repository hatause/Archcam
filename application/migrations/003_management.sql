ALTER TABLE users ADD COLUMN blocked_until timestamptz;
ALTER TABLE bookings ADD COLUMN reason text CHECK(reason IN ('self','admin','no_show')),
 ADD COLUMN arrived boolean NOT NULL DEFAULT false;
ALTER TABLE camera_occupancy ADD COLUMN fault text, ADD COLUMN empty_since timestamptz;
CREATE TABLE activity(room text REFERENCES rooms,minute timestamptz,occupied boolean NOT NULL,PRIMARY KEY(minute,room));

CREATE FUNCTION track_empty() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
 NEW.empty_since:=NULL;
 IF NEW.fault IS NULL THEN
   IF NEW.present=0 THEN
     NEW.empty_since:=CASE WHEN OLD.empty_since IS NOT NULL AND NEW.seen-OLD.seen<=interval '20 seconds' THEN OLD.empty_since ELSE NEW.seen END;
   END IF;
 END IF;
 RETURN NEW;
END $$;
CREATE TRIGGER empty_time BEFORE INSERT OR UPDATE ON camera_occupancy FOR EACH ROW EXECUTE FUNCTION track_empty();
CREATE FUNCTION record_camera() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
 IF NEW.fault IS NULL THEN
   IF NEW.present=1 THEN
     UPDATE bookings SET arrived=true WHERE room=NEW.room AND NOT arrived AND cancelled IS NULL AND NEW.seen>=starts AND NEW.seen<ends;
   END IF;
   INSERT INTO activity VALUES(NEW.room,date_trunc('minute',NEW.seen),NEW.present=1)
    ON CONFLICT(minute,room) DO UPDATE SET occupied=true WHERE excluded.occupied AND NOT activity.occupied;
 END IF;
 RETURN NEW;
END $$;
CREATE TRIGGER camera_history AFTER INSERT OR UPDATE ON camera_occupancy FOR EACH ROW EXECUTE FUNCTION record_camera();

CREATE FUNCTION cleanup_room(target text) RETURNS int LANGUAGE plpgsql AS $$
DECLARE n int;
BEGIN
 PERFORM 1 FROM rooms WHERE name=target FOR UPDATE;
 UPDATE bookings b SET cancelled=clock_timestamp(),reason='no_show'
 FROM camera_occupancy c WHERE b.room=target AND c.room=target AND c.fault IS NULL
 AND c.present=0 AND c.seen>clock_timestamp()-interval '20 seconds'
 AND c.empty_since<=b.starts AND c.seen>=b.starts+interval '12 minutes'
 AND NOT b.arrived AND b.cancelled IS NULL AND b.ends>clock_timestamp();
 GET DIAGNOSTICS n=ROW_COUNT; RETURN n;
END $$;
CREATE FUNCTION pause_after_cancel() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
 IF NEW.reason='self' AND OLD.cancelled IS NULL AND NEW.cancelled IS NOT NULL THEN
 UPDATE users SET blocked_until=NEW.cancelled+interval '5 minutes' WHERE id=NEW.owner;
 END IF;
 RETURN NEW;
END $$;
CREATE TRIGGER pause_booking AFTER UPDATE ON bookings FOR EACH ROW EXECUTE FUNCTION pause_after_cancel();
CREATE FUNCTION check_pause() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE until_at timestamptz;
BEGIN
 SELECT blocked_until INTO until_at FROM users WHERE id=NEW.owner FOR UPDATE;
 IF until_at>clock_timestamp() THEN RAISE EXCEPTION 'cooldown' USING ERRCODE='P0500'; END IF;
 RETURN NEW;
END $$;
CREATE TRIGGER enforce_pause BEFORE INSERT ON bookings FOR EACH ROW EXECUTE FUNCTION check_pause();

