-- Historical sessions have no reliable business date or shift attribution.
ALTER TABLE cash_sessions ADD COLUMN business_date TEXT;
ALTER TABLE cash_sessions ADD COLUMN shift TEXT CHECK(shift IS NULL OR shift IN ('manana','tarde'));

CREATE TRIGGER cash_session_business_shift_insert
BEFORE INSERT ON cash_sessions
WHEN (NEW.business_date IS NULL) != (NEW.shift IS NULL)
BEGIN
    SELECT RAISE(ABORT,'La fecha comercial y el turno deben informarse juntos');
END;

CREATE TRIGGER cash_session_business_shift_update
BEFORE UPDATE OF business_date,shift ON cash_sessions
WHEN (NEW.business_date IS NULL) != (NEW.shift IS NULL)
BEGIN
    SELECT RAISE(ABORT,'La fecha comercial y el turno deben informarse juntos');
END;

CREATE UNIQUE INDEX cash_session_business_shift
ON cash_sessions(business_date,shift)
WHERE business_date IS NOT NULL AND shift IS NOT NULL;

PRAGMA user_version=5;
