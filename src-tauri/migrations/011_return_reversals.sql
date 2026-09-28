-- Previous returns have no reliable user attribution.
ALTER TABLE returns ADD COLUMN actor_user_id TEXT REFERENCES users(id);

-- A reversal is a separate immutable event. The original return stays in place.
CREATE TABLE return_reversals(
    id TEXT PRIMARY KEY,
    request_key TEXT NOT NULL UNIQUE,
    return_id TEXT NOT NULL UNIQUE REFERENCES returns(id),
    actor_user_id TEXT NOT NULL REFERENCES users(id),
    reason TEXT NOT NULL CHECK(length(trim(reason)) BETWEEN 1 AND 2000),
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);

-- Post-close cash events live outside cash_movements and never change a closed
-- session's stored expected/count totals.
CREATE TABLE cash_compensations(
    id TEXT PRIMARY KEY,
    session_id TEXT NOT NULL REFERENCES cash_sessions(id),
    return_id TEXT UNIQUE REFERENCES returns(id),
    reversal_id TEXT UNIQUE REFERENCES return_reversals(id),
    actor_user_id TEXT NOT NULL REFERENCES users(id),
    amount INTEGER NOT NULL CHECK(amount != 0),
    reason TEXT NOT NULL CHECK(length(trim(reason)) BETWEEN 1 AND 2000),
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    CHECK((return_id IS NOT NULL) != (reversal_id IS NOT NULL)),
    CHECK((return_id IS NOT NULL AND amount < 0) OR (reversal_id IS NOT NULL AND amount > 0))
);
CREATE INDEX cash_compensations_by_session ON cash_compensations(session_id,created_at);

CREATE TRIGGER cash_compensation_closed_session BEFORE INSERT ON cash_compensations
WHEN NOT EXISTS(SELECT 1 FROM cash_sessions WHERE id=NEW.session_id AND closed_at IS NOT NULL)
  OR (NEW.return_id IS NOT NULL AND NOT EXISTS(
      SELECT 1 FROM returns r JOIN sales s ON s.id=r.sale_id
      WHERE r.id=NEW.return_id AND s.session_id=NEW.session_id AND s.payment='efectivo'
  ))
  OR (NEW.reversal_id IS NOT NULL AND NOT EXISTS(
      SELECT 1 FROM return_reversals rr JOIN returns r ON r.id=rr.return_id
      JOIN sales s ON s.id=r.sale_id
      WHERE rr.id=NEW.reversal_id AND s.session_id=NEW.session_id AND s.payment='efectivo'
  ))
BEGIN
    SELECT RAISE(ABORT,'La compensación no corresponde a una devolución de caja cerrada');
END;

CREATE TRIGGER return_no_delete BEFORE DELETE ON returns BEGIN SELECT RAISE(ABORT,'La devolución no se puede borrar'); END;
CREATE TRIGGER return_line_no_delete BEFORE DELETE ON return_lines BEGIN SELECT RAISE(ABORT,'La línea de devolución no se puede borrar'); END;
CREATE TRIGGER return_reversal_no_update BEFORE UPDATE ON return_reversals BEGIN SELECT RAISE(ABORT,'La reversión no se puede modificar'); END;
CREATE TRIGGER return_reversal_no_delete BEFORE DELETE ON return_reversals BEGIN SELECT RAISE(ABORT,'La reversión no se puede borrar'); END;
CREATE TRIGGER cash_compensation_no_update BEFORE UPDATE ON cash_compensations BEGIN SELECT RAISE(ABORT,'La compensación no se puede modificar'); END;
CREATE TRIGGER cash_compensation_no_delete BEFORE DELETE ON cash_compensations BEGIN SELECT RAISE(ABORT,'La compensación no se puede borrar'); END;

PRAGMA user_version=11;
