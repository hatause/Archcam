CREATE EXTENSION IF NOT EXISTS btree_gist;
CREATE TABLE rooms(
 name text PRIMARY KEY CHECK(length(name) BETWEEN 1 AND 64),
 campus text NOT NULL DEFAULT '',threshold real NOT NULL DEFAULT 0.45 CHECK(threshold BETWEEN .1 AND .95));
CREATE TABLE users(id text PRIMARY KEY);
CREATE TABLE camera_occupancy(
 room text PRIMARY KEY REFERENCES rooms, present smallint NOT NULL CHECK(present IN (0,1)),
 confidence real NOT NULL CHECK(confidence BETWEEN 0 AND 1), seen timestamptz NOT NULL);
CREATE TABLE schedule_entries(
 room text REFERENCES rooms NOT NULL, weekday int NOT NULL CHECK(weekday BETWEEN 1 AND 7),
 start_min int NOT NULL CHECK(start_min>=0),end_min int NOT NULL CHECK(end_min<=1440 AND end_min>start_min),
 subject text NOT NULL,teacher text NOT NULL DEFAULT '',
 EXCLUDE USING gist(room WITH =,weekday WITH =, int4range(start_min,end_min,'[)') WITH &&));
CREATE TABLE bookings(
 id bigserial PRIMARY KEY,room text NOT NULL REFERENCES rooms, owner text NOT NULL REFERENCES users,
 starts timestamptz NOT NULL,ends timestamptz NOT NULL CHECK(ends>starts),cancelled timestamptz,
 EXCLUDE USING gist(room WITH =, tstzrange(starts,ends,'[)') WITH &&) WHERE(cancelled IS NULL));
CREATE INDEX booking_user ON bookings(owner,ends) WHERE cancelled IS NULL;
-- Weekly lessons in local civil time, including the next occurrence of today's classes.
CREATE FUNCTION lessons(at_time timestamptz) RETURNS TABLE(room text,subject text,teacher text,s timestamptz,e timestamptz)
LANGUAGE sql STABLE AS $$
 SELECT t.room,t.subject,t.teacher,
 (d::timestamp+make_interval(mins=>start_min)) AT TIME ZONE 'Asia/Almaty',
 (d::timestamp+make_interval(mins=>end_min)) AT TIME ZONE 'Asia/Almaty'
 FROM schedule_entries t CROSS JOIN generate_series(0,7) i
 CROSS JOIN LATERAL (SELECT (at_time AT TIME ZONE 'Asia/Almaty')::date+i d) dt
 WHERE extract(isodow FROM d)=weekday
$$;
CREATE FUNCTION availability(at_time timestamptz,duration int,actor text)
RETURNS TABLE(name text,campus text,threshold real,camera smallint,stale bool,confidence real,lesson text,next_lesson text,booking text,mine bigint,free bool,until_time text)
LANGUAGE sql STABLE AS $$
 SELECT r.name,r.campus,r.threshold,CASE WHEN fresh THEN c.present END,c.room IS NOT NULL AND NOT fresh,
 CASE WHEN fresh THEN c.confidence END,
 CASE WHEN l.s<=at_time THEN l.subject||' · '||l.teacher||' → '||to_char(l.e AT TIME ZONE 'Asia/Almaty','HH24:MI') END,
 upcoming.label,
 to_char(b.ends AT TIME ZONE 'Asia/Almaty','HH24:MI'),CASE WHEN b.owner=actor THEN b.id END,
 (c.room IS NULL OR (fresh AND c.present=0)) AND b.id IS NULL AND (l.s IS NULL OR l.s>=at_time+make_interval(mins=>duration)),
 CASE WHEN l.s>at_time THEN to_char(l.s AT TIME ZONE 'Asia/Almaty','DD.MM HH24:MI') END
 FROM rooms r LEFT JOIN camera_occupancy c ON c.room=r.name
 CROSS JOIN LATERAL (SELECT c.seen>at_time-interval '20 seconds' fresh) f
 LEFT JOIN LATERAL (SELECT * FROM lessons(at_time) v WHERE v.room=r.name AND v.e>at_time ORDER BY s LIMIT 1) l ON true
 LEFT JOIN LATERAL (SELECT to_char(v.s AT TIME ZONE 'Asia/Almaty','DD.MM HH24:MI')||' '||v.subject label FROM lessons(at_time) v WHERE v.room=r.name AND v.s>at_time ORDER BY s LIMIT 1) upcoming ON true
 LEFT JOIN bookings b ON b.room=r.name AND b.cancelled IS NULL AND b.starts<=at_time AND b.ends>at_time
$$;
