use std::str::FromStr;

use simplex::elements::{FinalTransaction, PartialOutput, Utxo};
use simplex::provider::ProviderTrait;
use simplex::simplicityhl::elements::{AssetId, OutPoint, Script, Txid};

use crate::error::SessionError;
use crate::session::Session;

#[derive(Debug, Clone)]
pub struct SelectedUtxos {
    asset_id: AssetId,
    utxos: Vec<Utxo>,
    total_amount: u64,
    needed_amount: u64,
}

impl SelectedUtxos {
    pub fn asset_id(&self) -> AssetId {
        self.asset_id
    }

    pub fn utxos(&self) -> &[Utxo] {
        &self.utxos
    }

    pub fn into_utxos(self) -> Vec<Utxo> {
        self.utxos
    }

    pub fn total_amount(&self) -> u64 {
        self.total_amount
    }

    pub fn needed_amount(&self) -> u64 {
        self.needed_amount
    }

    pub fn change_amount(&self) -> u64 {
        self.total_amount - self.needed_amount
    }

    pub fn has_change(&self) -> bool {
        self.change_amount() > 0
    }

    pub fn any_confidential(&self) -> bool {
        self.utxos.iter().any(|utxo| utxo.secrets.is_some())
    }

    /// Adds UTXOs of the same asset from `candidates` until `count` are selected or there are no
    /// more, for a transaction that needs that many inputs whatever they hold.
    pub(crate) fn extended_to(
        mut self,
        count: usize,
        candidates: impl IntoIterator<Item = Utxo>,
    ) -> Self {
        for utxo in candidates {
            if self.utxos.len() >= count {
                break;
            }

            let (Ok(asset), Ok(amount)) = (utxo.asset(), utxo.amount()) else {
                continue;
            };

            let already_selected = self
                .utxos
                .iter()
                .any(|selected| selected.outpoint == utxo.outpoint);

            if asset != self.asset_id || already_selected {
                continue;
            }

            self.total_amount = self.total_amount.saturating_add(amount);
            self.utxos.push(utxo);
        }

        self
    }
}

pub fn select_utxos_for_amount(
    utxos: impl IntoIterator<Item = Utxo>,
    asset_id: AssetId,
    needed_amount: u64,
) -> Option<SelectedUtxos> {
    if needed_amount == 0 {
        return Some(SelectedUtxos {
            asset_id,
            utxos: Vec::new(),
            total_amount: 0,
            needed_amount: 0,
        });
    }

    let mut selected = Vec::new();
    let mut total_amount = 0u64;

    for utxo in utxos {
        // An output we cannot read cannot fund the transaction, and must not block usable funds.
        let (Ok(asset), Ok(amount)) = (utxo.asset(), utxo.amount()) else {
            continue;
        };
        if asset != asset_id {
            continue;
        }

        total_amount = total_amount.saturating_add(amount);
        selected.push(utxo);

        if total_amount >= needed_amount {
            return Some(SelectedUtxos {
                asset_id,
                utxos: selected,
                total_amount,
                needed_amount,
            });
        }
    }

    None
}

/// What a UTXO the indexer points at has to hold to be the expected one.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Holding {
    /// Anything: the script alone identifies the UTXO.
    Any,
    /// Some explicit amount of the asset.
    Asset(AssetId),
    /// Exactly one explicit unit of the asset.
    Nft(AssetId),
}

impl Holding {
    fn matches(self, utxo: &Utxo) -> bool {
        match self {
            Self::Any => true,
            Self::Asset(asset_id) => utxo.txout.asset.explicit() == Some(asset_id),
            Self::Nft(asset_id) => {
                utxo.txout.asset.explicit() == Some(asset_id)
                    && utxo.txout.value.explicit() == Some(1)
            }
        }
    }
}

/// Parses an outpoint the indexer reported.
pub(crate) fn parse_outpoint(txid: &str, vout: u32) -> Result<OutPoint, SessionError> {
    let txid = Txid::from_str(txid).map_err(|_| SessionError::InvalidIndexerOutpoint {
        txid: txid.to_owned(),
    })?;

    Ok(OutPoint::new(txid, vout))
}

fn find_utxo(
    utxos: impl IntoIterator<Item = Utxo>,
    outpoint: OutPoint,
    holding: Holding,
) -> Option<Utxo> {
    utxos
        .into_iter()
        .find(|utxo| utxo.outpoint == outpoint && holding.matches(utxo))
}

impl Session {
    /// The UTXO at `outpoint` locked by `script_pubkey`, if it holds `holding`.
    pub(crate) fn fetch_script_utxo(
        &self,
        script_pubkey: &Script,
        outpoint: OutPoint,
        holding: Holding,
    ) -> Result<Option<Utxo>, SessionError> {
        let utxos = self.provider().fetch_scripthash_utxos(script_pubkey)?;

        Ok(find_utxo(utxos, outpoint, holding))
    }

    /// The signer's NFT of `asset_id` at `outpoint`.
    pub(crate) fn fetch_wallet_nft(
        &self,
        asset_id: AssetId,
        outpoint: OutPoint,
    ) -> Result<Option<Utxo>, SessionError> {
        let utxos = self.signer().get_utxos_asset(asset_id)?;

        Ok(find_utxo(utxos, outpoint, Holding::Nft(asset_id)))
    }

    /// Sends the change of `selection` back to the signer, blinded if any selected UTXO was.
    pub(crate) fn add_change_output(
        &self,
        transaction: &mut FinalTransaction,
        selection: &SelectedUtxos,
    ) {
        if !selection.has_change() {
            return;
        }

        let change_output = PartialOutput::new(
            self.signer().get_address().script_pubkey(),
            selection.change_amount(),
            selection.asset_id(),
        );

        let change_output = if selection.any_confidential() {
            change_output.with_blinding_key(self.signer().get_blinding_public_key())
        } else {
            change_output
        };

        transaction.add_output(change_output);
    }
}

#[cfg(test)]
mod tests {
    use simplex::elements::Utxo;
    use simplex::simplicityhl::elements::confidential::{AssetBlindingFactor, ValueBlindingFactor};
    use simplex::simplicityhl::elements::{AssetId, OutPoint, TxOut, TxOutSecrets, Txid};

    use super::{SelectedUtxos, select_utxos_for_amount};

    fn asset() -> AssetId {
        AssetId::from_byte_array([0xAAu8; 32])
    }

    fn other_asset() -> AssetId {
        AssetId::from_byte_array([0xBBu8; 32])
    }

    fn txid(byte: u8) -> Txid {
        Txid::from_byte_array([byte; 32])
    }

    fn explicit_utxo(vout: u32, amount: u64, asset_id: AssetId) -> Utxo {
        Utxo {
            outpoint: OutPoint::new(txid(vout as u8), vout),
            txout: TxOut::new_fee(amount, asset_id),
            secrets: None,
        }
    }

    fn confidential_utxo(vout: u32, amount: u64, asset_id: AssetId) -> Utxo {
        Utxo {
            outpoint: OutPoint::new(txid(0x80 | vout as u8), vout),
            txout: TxOut::default(),
            secrets: Some(TxOutSecrets::new(
                asset_id,
                AssetBlindingFactor::zero(),
                amount,
                ValueBlindingFactor::zero(),
            )),
        }
    }

    #[test]
    fn selects_single_sufficient_utxo() {
        let selected = select_utxos_for_amount(
            [
                explicit_utxo(0, 15_000, asset()),
                explicit_utxo(1, 5_000, asset()),
            ],
            asset(),
            10_000,
        )
        .expect("enough funds");

        assert_eq!(selected.asset_id(), asset());
        assert_eq!(selected.utxos().len(), 1);
        assert_eq!(selected.total_amount(), 15_000);
        assert_eq!(selected.change_amount(), 5_000);
        assert!(selected.has_change());
        assert!(!selected.any_confidential());
    }

    #[test]
    fn accumulates_multiple_utxos_until_amount_is_met() {
        let selected = select_utxos_for_amount(
            [
                explicit_utxo(0, 6_000, asset()),
                explicit_utxo(1, 5_000, asset()),
            ],
            asset(),
            10_000,
        )
        .expect("enough when combined");

        assert_eq!(selected.utxos().len(), 2);
        assert_eq!(selected.total_amount(), 11_000);
        assert_eq!(selected.change_amount(), 1_000);
    }

    #[test]
    fn skips_utxos_of_other_assets() {
        let selected = select_utxos_for_amount(
            [
                explicit_utxo(0, 20_000, other_asset()),
                explicit_utxo(1, 6_000, asset()),
                explicit_utxo(2, 5_000, asset()),
            ],
            asset(),
            10_000,
        )
        .expect("should ignore foreign asset");

        assert_eq!(selected.utxos().len(), 2);
        assert_eq!(selected.total_amount(), 11_000);
        assert!(
            selected
                .utxos()
                .iter()
                .all(|utxo| utxo.asset() == Ok(asset()))
        );
    }

    #[test]
    fn returns_none_when_combined_amount_is_insufficient() {
        assert!(
            select_utxos_for_amount(
                [
                    explicit_utxo(0, 4_000, asset()),
                    explicit_utxo(1, 5_000, asset()),
                ],
                asset(),
                10_000,
            )
            .is_none()
        );
    }

    #[test]
    fn supports_confidential_amounts_via_amount() {
        let selected = select_utxos_for_amount(
            [
                confidential_utxo(0, 4_000, asset()),
                confidential_utxo(1, 7_000, asset()),
            ],
            asset(),
            10_000,
        )
        .expect("confidential amounts should count");

        assert_eq!(selected.utxos().len(), 2);
        assert_eq!(selected.total_amount(), 11_000);
        assert!(selected.any_confidential());
    }

    #[test]
    fn mixes_explicit_and_confidential_utxos() {
        let selected = select_utxos_for_amount(
            [
                explicit_utxo(0, 3_000, asset()),
                confidential_utxo(1, 8_000, asset()),
            ],
            asset(),
            10_000,
        )
        .expect("mixed selection");

        assert_eq!(selected.utxos().len(), 2);
        assert!(selected.any_confidential());
    }

    #[test]
    fn skips_utxos_with_unreadable_asset_or_amount() {
        let unreadable = Utxo {
            outpoint: OutPoint::new(txid(0x40), 0),
            txout: TxOut::default(),
            secrets: None,
        };

        let selected = select_utxos_for_amount(
            [unreadable, explicit_utxo(1, 10_000, asset())],
            asset(),
            10_000,
        )
        .expect("the readable utxo should fund the selection");

        assert_eq!(selected.utxos().len(), 1);
        assert_eq!(selected.utxos()[0].outpoint.vout, 1);
        assert_eq!(selected.total_amount(), 10_000);
    }

    #[test]
    fn zero_needed_returns_empty_selection() {
        let selected = select_utxos_for_amount([explicit_utxo(0, 1_000, asset())], asset(), 0)
            .expect("zero needed");

        assert_eq!(selected.asset_id(), asset());
        assert!(selected.utxos().is_empty());
        assert_eq!(selected.total_amount(), 0);
        assert!(!selected.has_change());
    }

    #[test]
    fn extended_to_adds_only_other_readable_utxos_of_the_asset() {
        let unreadable = Utxo {
            outpoint: OutPoint::new(txid(0x40), 0),
            txout: TxOut::default(),
            secrets: None,
        };
        let wallet = [
            explicit_utxo(0, 10_000, asset()),
            unreadable,
            explicit_utxo(1, 1_000, other_asset()),
            confidential_utxo(2, 3_000, asset()),
            explicit_utxo(3, 4_000, asset()),
        ];

        let selected = select_utxos_for_amount(wallet.clone(), asset(), 10_000)
            .expect("enough funds")
            .extended_to(2, wallet);

        let vouts: Vec<u32> = selected
            .utxos()
            .iter()
            .map(|utxo| utxo.outpoint.vout)
            .collect();
        assert_eq!(vouts, [0, 2]);
        assert_eq!(selected.total_amount(), 13_000);
        assert_eq!(selected.change_amount(), 3_000);
    }

    #[test]
    fn extended_to_keeps_a_selection_that_is_large_enough() {
        let wallet = [
            explicit_utxo(0, 6_000, asset()),
            explicit_utxo(1, 5_000, asset()),
            explicit_utxo(2, 4_000, asset()),
        ];

        let selected = select_utxos_for_amount(wallet.clone(), asset(), 10_000)
            .expect("enough when combined")
            .extended_to(2, wallet);

        assert_eq!(selected.utxos().len(), 2);
        assert_eq!(selected.total_amount(), 11_000);
    }

    #[test]
    fn extended_to_never_selects_a_utxo_twice() {
        let wallet = [explicit_utxo(0, 10_000, asset())];

        let selected = select_utxos_for_amount(wallet.clone(), asset(), 10_000)
            .expect("enough funds")
            .extended_to(2, wallet);

        assert_eq!(selected.utxos().len(), 1);
        assert_eq!(selected.total_amount(), 10_000);
    }

    #[test]
    fn into_utxos_consumes_selection() {
        let selected: SelectedUtxos =
            select_utxos_for_amount([explicit_utxo(0, 10_000, asset())], asset(), 10_000).unwrap();
        let utxos = selected.into_utxos();
        assert_eq!(utxos.len(), 1);
        assert_eq!(utxos[0].amount(), Ok(10_000));
    }
}
