use simplex::TestContext;
use simplex::simplicityhl::elements::AssetId;
use simplex::transaction::{FinalTransaction, NativeSignature, PartialInput, PartialOutput, UTXO};

use lending_contracts_v2::lender_principal_vault::LenderPrincipalVaultParameters;
use lending_contracts_v2::lending_offer::layout::{
    AcceptInput, BorrowerOfferAcceptOutput, LenderOfferAcceptOutput,
};
use lending_contracts_v2::lending_offer::{
    LendingOffer, LendingOfferParameters, LendingOfferStorage, OfferParties, OfferTerms,
    PendingOfferUtxos, PriceWitness,
};

use crate::support::chain;
use crate::support::oracle::{Oracle, PRICE_FEED_ID};

pub const COLLATERAL_AMOUNT: u64 = 2_000_000;
pub const PRINCIPAL_AMOUNT: u64 = 1_000_000;
pub const OFFER_DURATION: u64 = 30 * 24 * 60 * 60;
/// 5% a year.
pub const INTEREST_RATE: u64 = 5_000;
/// The offer is liquidatable once the debt reaches 80% of the collateral value.
pub const LIQUIDATION_LOAN_TO_VALUE: u64 = 80_000;
/// The time the offers are accepted at.
pub const ACCEPTANCE_TIME: u64 = 1_700_000_000;

/// 10% of the supplied fee goes to the protocol.
const PROTOCOL_FEE_RATE: u64 = 10_000;
const MIN_VAULT_BALANCE: u64 = 1_000;
/// 5% of the locked collateral goes to the protocol on a third-party liquidation.
const LIQUIDATION_COLLATERAL_FEE_RATE: u64 = 5_000;

/// The principal and the collateral the signer holds to play every party with.
const ASSET_SUPPLY: u64 = 1_000_000_000_000;
const NFT_AMOUNT: u64 = 1;

/// Which party creates the offer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Creator {
    /// The borrower locks the collateral and waits for a lender.
    Borrower,
    /// The lender locks the principal and waits for a borrower.
    Lender,
}

/// The assets of an offer, all issued to the default signer, which plays every party.
#[derive(Debug, Clone, Copy)]
pub struct Assets {
    pub principal: AssetId,
    pub collateral: AssetId,
    pub lending_offer: AssetId,
    pub lender_nft: AssetId,
    pub borrower_nft: AssetId,
    pub harvester: AssetId,
}

impl Assets {
    fn issue(context: &TestContext) -> anyhow::Result<Self> {
        Ok(Self {
            principal: chain::issue_asset(context, ASSET_SUPPLY)?,
            collateral: chain::issue_asset(context, ASSET_SUPPLY)?,
            lending_offer: chain::issue_asset(context, NFT_AMOUNT)?,
            lender_nft: chain::issue_asset(context, NFT_AMOUNT)?,
            borrower_nft: chain::issue_asset(context, NFT_AMOUNT)?,
            harvester: chain::issue_asset(context, NFT_AMOUNT)?,
        })
    }
}

/// An output of an accept, wherever the kind of the offer places it.
#[derive(Debug, Clone, Copy)]
pub enum AcceptOutput {
    CounterpartyNft,
    Offer,
    Collateral,
    /// Only in the accept of a borrower offer.
    BorrowerPrincipal,
    Tick,
    Verifier,
}

/// An accept transaction and the active offer it creates.
pub struct Accept {
    pub tx: FinalTransaction,
    pub next: LendingOffer,
    creator: Creator,
}

impl Accept {
    pub const OFFER_INPUT: usize = Self::input(AcceptInput::Offer);

    pub const fn input(input: AcceptInput) -> usize {
        input.index() as usize
    }

    pub fn output(&self, output: AcceptOutput) -> usize {
        let index = match self.creator {
            Creator::Borrower => match output {
                AcceptOutput::CounterpartyNft => BorrowerOfferAcceptOutput::CounterpartyNft,
                AcceptOutput::Offer => BorrowerOfferAcceptOutput::Offer,
                AcceptOutput::Collateral => BorrowerOfferAcceptOutput::Collateral,
                AcceptOutput::BorrowerPrincipal => BorrowerOfferAcceptOutput::BorrowerPrincipal,
                AcceptOutput::Tick => BorrowerOfferAcceptOutput::Tick,
                AcceptOutput::Verifier => BorrowerOfferAcceptOutput::Verifier,
            }
            .index(),
            Creator::Lender => match output {
                AcceptOutput::CounterpartyNft => LenderOfferAcceptOutput::CounterpartyNft,
                AcceptOutput::Offer => LenderOfferAcceptOutput::Offer,
                AcceptOutput::Collateral => LenderOfferAcceptOutput::Collateral,
                AcceptOutput::BorrowerPrincipal => {
                    panic!("the accept of a lender offer pays the principal out freely")
                }
                AcceptOutput::Tick => LenderOfferAcceptOutput::Tick,
                AcceptOutput::Verifier => LenderOfferAcceptOutput::Verifier,
            }
            .index(),
        };

        index as usize
    }
}

/// A pending offer on the chain: the offer UTXO with the counterparty NFT and the locked asset under
/// its ScriptAuth, and the oracle that prices it.
pub struct PendingFixture {
    pub creator: Creator,
    pub oracle: Oracle,
    pub assets: Assets,
    pub offer: LendingOffer,
    pub utxos: PendingOfferUtxos,
}

impl PendingFixture {
    /// Issues the assets and creates a pending offer of `creator`.
    pub fn deploy(context: &TestContext, creator: Creator) -> anyhow::Result<Self> {
        let oracle = Oracle::deploy(context)?;
        let assets = Assets::issue(context)?;

        let parameters = LendingOfferParameters {
            vault_parameters: LenderPrincipalVaultParameters {
                principal_asset_id: assets.principal,
                protocol_harvester_asset_id: assets.harvester,
                protocol_fee_rate: PROTOCOL_FEE_RATE,
                min_vault_balance: MIN_VAULT_BALANCE,
            },
            collateral_asset_id: assets.collateral,
            tick_utxo_asset_id: oracle.tick_asset(),
            verifier_utxo_asset_id: oracle.verifier_asset(),
            price_feed_id: PRICE_FEED_ID,
            liquidation_collateral_fee_rate: LIQUIDATION_COLLATERAL_FEE_RATE,
        };
        let storage = LendingOfferStorage::pending(
            OfferTerms {
                is_borrower_offer: creator == Creator::Borrower,
                collateral_amount: COLLATERAL_AMOUNT,
                principal_amount: PRINCIPAL_AMOUNT,
                offer_duration: OFFER_DURATION,
                interest_rate: INTEREST_RATE,
                liquidation_loan_to_value: LIQUIDATION_LOAN_TO_VALUE,
            },
            OfferParties {
                lender_asset_id: assets.lender_nft,
                borrower_asset_id: assets.borrower_nft,
            },
        );
        let offer = LendingOffer::new(
            parameters,
            storage,
            assets.lending_offer,
            *context.get_network(),
        );

        let (counterparty_nft, locked_asset, locked_amount) = match creator {
            Creator::Borrower => (assets.lender_nft, assets.collateral, COLLATERAL_AMOUNT),
            Creator::Lender => (assets.borrower_nft, assets.principal, PRINCIPAL_AMOUNT),
        };
        let script_auth = offer.script_auth();

        let mut ft = FinalTransaction::new();
        offer.attach_creation(&mut ft)?;
        script_auth.attach_creation(&mut ft, NFT_AMOUNT, counterparty_nft);
        script_auth.attach_creation(&mut ft, locked_amount, locked_asset);

        for asset in [assets.lending_offer, counterparty_nft] {
            spend_signer_utxo(&mut ft, &chain::signer_utxo(context, asset)?);
        }
        pay_in(
            &mut ft,
            &chain::largest_signer_utxo(context, locked_asset)?,
            locked_amount,
        );

        let txid = chain::broadcast(context, &ft)?;
        let script_auth_script = script_auth.get_script_pubkey();
        let utxos = PendingOfferUtxos {
            offer: chain::output_of(context, txid, &offer.get_script_pubkey(), |_| true)?,
            counterparty_nft: chain::output_of(context, txid, &script_auth_script, |utxo| {
                utxo.explicit_asset() == counterparty_nft
            })?,
            locked_asset: chain::output_of(context, txid, &script_auth_script, |utxo| {
                utxo.explicit_asset() == locked_asset
            })?,
        };

        Ok(Self {
            creator,
            oracle,
            assets,
            offer,
            utxos,
        })
    }

    /// The signer accepts the offer at `now` with `price`, spending a new Tick and Verifier.
    ///
    /// The acceptor keeps the counterparty NFT and pays in what the creator did not lock: the
    /// principal, under the AssetAuth of the borrower NFT, for a borrower offer, or the collateral for
    /// a lender offer, which pays the locked principal out to the acceptor.
    pub fn accept(
        &self,
        context: &TestContext,
        price: PriceWitness,
        now: u64,
    ) -> anyhow::Result<Accept> {
        let tick = self.oracle.tick(context, now)?;
        let verifier = self.oracle.verifier(context)?;
        let signer_script = chain::signer_script(context);

        let mut tx = FinalTransaction::new();

        // Inputs: the offer, the counterparty NFT and the locked asset, the Tick and the Verifier
        let next = self
            .offer
            .attach_accept(&mut tx, self.utxos.clone(), price, now);
        spend_signer_utxo(&mut tx, &tick);
        self.oracle.attach_verifier(&mut tx, verifier);

        // Outputs: the counterparty NFT to the acceptor, the active offer and its collateral
        tx.add_output(PartialOutput::new(
            signer_script.clone(),
            NFT_AMOUNT,
            self.utxos.counterparty_nft.explicit_asset(),
        ));
        next.attach_creation(&mut tx)?;

        let is_borrower_offer = self.creator == Creator::Borrower;

        if is_borrower_offer {
            tx.add_output(PartialOutput::new(
                self.offer.borrower_auth().get_script_pubkey(),
                PRINCIPAL_AMOUNT,
                self.assets.principal,
            ));
        }

        // The Tick and the Verifier burned whole
        tx.add_output(PartialOutput::new(
            chain::burn_script(),
            now,
            self.oracle.tick_asset(),
        ));
        tx.add_output(PartialOutput::new(
            chain::burn_script(),
            1,
            self.oracle.verifier_asset(),
        ));

        // What the acceptor pays in after the fixed positions
        if is_borrower_offer {
            pay_in(
                &mut tx,
                &chain::largest_signer_utxo(context, self.assets.principal)?,
                PRINCIPAL_AMOUNT,
            );
        } else {
            tx.add_output(PartialOutput::new(
                signer_script,
                PRINCIPAL_AMOUNT,
                self.assets.principal,
            ));
            pay_in(
                &mut tx,
                &chain::largest_signer_utxo(context, self.assets.collateral)?,
                COLLATERAL_AMOUNT,
            );
        }

        Ok(Accept {
            tx,
            next,
            creator: self.creator,
        })
    }
}

/// Spends a UTXO of the default signer.
fn spend_signer_utxo(tx: &mut FinalTransaction, utxo: &UTXO) {
    tx.add_input(
        PartialInput::new(utxo.clone()),
        Some(NativeSignature::Ecdsa),
    );
}

/// Pays `amount` into the transaction from the signer's `utxo`, with the change back to it.
fn pay_in(tx: &mut FinalTransaction, utxo: &UTXO, amount: u64) {
    let change = utxo
        .explicit_amount()
        .checked_sub(amount)
        .expect("the signer holds enough");

    spend_signer_utxo(tx, utxo);

    if change > 0 {
        tx.add_output(PartialOutput::new(
            utxo.txout.script_pubkey.clone(),
            change,
            utxo.explicit_asset(),
        ));
    }
}
