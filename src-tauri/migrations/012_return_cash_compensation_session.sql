-- A refund may have occurred in a later shift than its original sale.
-- Compensate the shift that recorded the refund, not the sale's shift.
DROP TRIGGER cash_compensation_closed_session;
CREATE TRIGGER cash_compensation_closed_session BEFORE INSERT ON cash_compensations
WHEN NOT EXISTS(SELECT 1 FROM cash_sessions WHERE id=NEW.session_id AND closed_at IS NOT NULL)
  OR (NEW.return_id IS NOT NULL AND NOT EXISTS(
      SELECT 1 FROM cash_movements m
      WHERE m.session_id=NEW.session_id AND m.reference=NEW.return_id AND m.kind='devolución'
  ))
  OR (NEW.reversal_id IS NOT NULL AND NOT EXISTS(
      SELECT 1 FROM return_reversals rr JOIN cash_movements m
        ON m.reference=rr.return_id AND m.kind='devolución'
      WHERE rr.id=NEW.reversal_id AND m.session_id=NEW.session_id
  ))
BEGIN
    SELECT RAISE(ABORT,'La compensación no corresponde a una devolución de caja cerrada');
END;

PRAGMA user_version=12;
