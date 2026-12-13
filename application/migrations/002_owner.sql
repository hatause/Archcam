-- Booking time is [starts,ends). Cancellation immediately releases the owner.
ALTER TABLE bookings ADD CONSTRAINT bookings_one_per_owner
EXCLUDE USING gist (owner WITH =, tstzrange(starts,ends,'[)') WITH &&)
WHERE (cancelled IS NULL);
