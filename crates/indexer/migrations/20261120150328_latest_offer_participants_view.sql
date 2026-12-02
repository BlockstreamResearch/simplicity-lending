-- The latest participant of an offer is the end of its NFT chain: a row whose spending tx
-- created no successor row. An NFT that was burned has no successor, so its last holder
-- stays the latest participant.
CREATE VIEW latest_offer_participants AS
SELECT
    participant.offer_id,
    participant.participant_type,
    participant.script_pubkey,
    participant.txid,
    participant.vout,
    participant.created_at_height,
    participant.spent_txid,
    participant.spent_at_height
FROM offer_participants participant
WHERE NOT EXISTS (
    SELECT 1
    FROM offer_participants successor
    WHERE successor.txid = participant.spent_txid
      AND successor.offer_id = participant.offer_id
      AND successor.participant_type = participant.participant_type
);

CREATE INDEX idx_offer_participants_offer_id_participant_type
ON offer_participants (offer_id, participant_type);

CREATE INDEX idx_offer_participants_script_pubkey_participant_type
ON offer_participants (script_pubkey, participant_type, offer_id);

CREATE INDEX idx_offer_utxos_offer_id
ON offer_utxos (offer_id);
