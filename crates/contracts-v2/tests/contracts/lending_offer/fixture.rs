use simplex::TestContext;
use simplex::simplicityhl::elements::AssetId;
use simplex::transaction::{FinalTransaction, NativeSignature, PartialInput, PartialOutput, UTXO};

use simplex::simplicityhl::elements::Txid;

use lending_contracts_v2::lender_principal_vault::{
    LenderPrincipalVault, LenderPrincipalVaultParameters, LenderPrincipalVaultStorage,
};
use lending_contracts_v2::lending_offer::layout::{
    AcceptInput, BorrowerOfferAcceptOutput, CancelInput, CancelOutput, FinalRepaymentInput,
    FinalRepaymentOutput, LenderLiquidationInput, LenderLiquidationOutput, LenderOfferAcceptOutput,
    PartialRepaymentInput, PartialRepaymentOutput, ThirdPartyLiquidationInput,
    ThirdPartyLiquidationOutput,
};
use lending_contracts_v2::lending_offer::{
    ActiveOfferUtxos, LendingOffer, LendingOfferParameters, LendingOfferStorage,
    LendingOfferWitnessBranch, OfferParties, OfferState, OfferTerms, PartialRepaymentAmounts,
    PendingOfferUtxos, PriceWitness, VaultPayment,
};
use lending_contracts_v2::utils::auth_transfer::AuthTransfer;

use crate::support::chain;
use crate::support::oracle::{Oracle, PRICE_FEED_ID};

pub const COLLATERAL_AMOUNT: u64 = 2_000_000;
pub const PRINCIPAL_AMOUNT: u64 = 1_000_000;
pub const DAY: u64 = 24 * 60 * 60;
pub const OFFER_DURATION: u64 = 30 * DAY;
/// 5% a year.
pub const INTEREST_RATE: u64 = 5_000;
/// The offer is liquidatable once the debt reaches 80% of the collateral value.
pub const LIQUIDATION_LOAN_TO_VALUE: u64 = 80_000;
/// The time the offers are accepted at.
pub const ACCEPTANCE_TIME: u64 = 1_700_000_000;

/// Prices carry 3 decimals.
pub const DECIMALS: u32 = 3;
/// One unit of the collateral is worth 1.5 of the principal. A price other than 1 tells the price
/// from its scale.
pub const PRICE: u64 = 1_500;
/// How long a price stays valid after the time it is used at.
pub const PRICE_VALIDITY: u64 = 60;

const MIN_VAULT_BALANCE: u64 = 1_000;

/// The shares the protocol takes.
#[derive(Debug, Clone, Copy)]
pub struct Rates {
    /// The share of the interest paid into the vault.
    pub protocol_fee: u64,
    /// The share of the locked collateral on a third-party liquidation.
    pub liquidation_collateral_fee: u64,
}

impl Default for Rates {
    /// 10% of the interest and 5% of the liquidated collateral.
    fn default() -> Self {
        Self {
            protocol_fee: 10_000,
            liquidation_collateral_fee: 5_000,
        }
    }
}

/// The principal and the collateral the signer holds to play every party with.
const ASSET_SUPPLY: u64 = 1_000_000_000_000;
const NFT_AMOUNT: u64 = 1;

/// Both kinds of offer.
pub const CREATORS: [Creator; 2] = [Creator::Borrower, Creator::Lender];

/// Which party creates the offer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Creator {
    /// The borrower locks the collateral and waits for a lender.
    Borrower,
    /// The lender locks the principal and waits for a borrower.
    Lender,
}

impl Creator {
    /// The NFT of the creator.
    fn nft(self, assets: &Assets) -> AssetId {
        match self {
            Self::Borrower => assets.borrower_nft,
            Self::Lender => assets.lender_nft,
        }
    }

    /// The NFT of the party that takes the other side.
    fn counterparty_nft(self, assets: &Assets) -> AssetId {
        match self {
            Self::Borrower => assets.lender_nft,
            Self::Lender => assets.borrower_nft,
        }
    }

    /// The asset the creator locks and its amount: the collateral of a borrower offer or the
    /// principal of a lender offer.
    fn locked(self, assets: &Assets) -> (AssetId, u64) {
        match self {
            Self::Borrower => (assets.collateral, COLLATERAL_AMOUNT),
            Self::Lender => (assets.principal, PRINCIPAL_AMOUNT),
        }
    }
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

/// A cancel transaction.
pub struct Cancel {
    pub tx: FinalTransaction,
}

impl Cancel {
    pub const OFFER_INPUT: usize = Self::input(CancelInput::Offer);

    pub const fn input(input: CancelInput) -> usize {
        input.index() as usize
    }

    pub const fn output(output: CancelOutput) -> usize {
        output.index() as usize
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
        Self::deploy_with(context, creator, Rates::default(), |_| {})
    }

    /// Like [`Self::deploy`], with the protocol taking `rates`.
    pub fn deploy_with_rates(
        context: &TestContext,
        creator: Creator,
        rates: Rates,
    ) -> anyhow::Result<Self> {
        Self::deploy_with(context, creator, rates, |_| {})
    }

    /// Like [`Self::deploy`], but with the state of the offer edited, the UTXOs staying those of
    /// a pending offer. Creating an offer runs no program, so any state can be put on the chain.
    pub fn deploy_with_state(
        context: &TestContext,
        creator: Creator,
        edit: impl FnOnce(&mut OfferState),
    ) -> anyhow::Result<Self> {
        Self::deploy_with(context, creator, Rates::default(), edit)
    }

    fn deploy_with(
        context: &TestContext,
        creator: Creator,
        rates: Rates,
        edit: impl FnOnce(&mut OfferState),
    ) -> anyhow::Result<Self> {
        let oracle = Oracle::deploy(context)?;
        let assets = Assets::issue(context)?;

        let parameters = LendingOfferParameters {
            vault_parameters: LenderPrincipalVaultParameters {
                principal_asset_id: assets.principal,
                protocol_harvester_asset_id: assets.harvester,
                protocol_fee_rate: rates.protocol_fee,
                min_vault_balance: MIN_VAULT_BALANCE,
            },
            collateral_asset_id: assets.collateral,
            tick_utxo_asset_id: oracle.tick_asset(),
            verifier_utxo_asset_id: oracle.verifier_asset(),
            price_feed_id: PRICE_FEED_ID,
            liquidation_collateral_fee_rate: rates.liquidation_collateral_fee,
        };
        let mut storage = LendingOfferStorage::pending(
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
        edit(&mut storage.state);

        let offer = LendingOffer::new(
            parameters,
            storage,
            assets.lending_offer,
            *context.get_network(),
        );

        let counterparty_nft = creator.counterparty_nft(&assets);
        let (locked_asset, locked_amount) = creator.locked(&assets);
        let script_auth = offer.script_auth();

        // The outputs of a pending offer, whatever its state says
        let mut ft = FinalTransaction::new();
        ft.add_output(PartialOutput::new(
            offer.get_script_pubkey(),
            NFT_AMOUNT,
            assets.lending_offer,
        ));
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

    /// The NFT of the party that created the offer.
    pub fn creator_nft(&self) -> AssetId {
        self.creator.nft(&self.assets)
    }

    /// The NFT of the party that takes the other side of the offer.
    pub fn counterparty_nft(&self) -> AssetId {
        self.creator.counterparty_nft(&self.assets)
    }

    /// The asset the creator locked and its amount.
    pub fn locked(&self) -> (AssetId, u64) {
        self.creator.locked(&self.assets)
    }

    /// Locks `amount` of the signer's `asset` under the ScriptAuth of the offer, next to the UTXOs
    /// the offer holds there.
    pub fn script_auth_utxo(
        &self,
        context: &TestContext,
        amount: u64,
        asset: AssetId,
    ) -> anyhow::Result<UTXO> {
        let script = self.offer.script_auth().get_script_pubkey();

        let mut ft = FinalTransaction::new();
        ft.add_output(PartialOutput::new(script.clone(), amount, asset));
        pay_in(
            &mut ft,
            &chain::largest_signer_utxo(context, asset)?,
            amount,
        );

        chain::created(context, &ft, &script, |utxo| {
            utxo.explicit_asset() == asset && utxo.explicit_amount() == amount
        })
    }

    /// The creator cancels the offer: it burns the offer, its NFT and the counterparty NFT, and
    /// takes the locked asset back.
    pub fn cancel(&self, context: &TestContext) -> anyhow::Result<Cancel> {
        let (locked_asset, locked_amount) = self.locked();

        let mut tx = FinalTransaction::new();

        // Inputs: the creator NFT, then the offer, the counterparty NFT and the locked asset
        spend_signer_utxo(&mut tx, &chain::signer_utxo(context, self.creator_nft())?);
        self.offer.attach_cancel(&mut tx, self.utxos.clone());

        // Outputs: the offer and both NFTs burned, then the locked asset back to the creator
        for asset in [
            self.assets.lending_offer,
            self.creator_nft(),
            self.counterparty_nft(),
        ] {
            tx.add_output(PartialOutput::new(chain::burn_script(), NFT_AMOUNT, asset));
        }
        tx.add_output(PartialOutput::new(
            chain::signer_script(context),
            locked_amount,
            locked_asset,
        ));

        Ok(Cancel { tx })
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

/// A partial repayment transaction, the offer after it and the vault it pays into.
pub struct Repayment {
    pub tx: FinalTransaction,
    pub next: LendingOffer,
    pub vault: LenderPrincipalVault,
}

impl Repayment {
    pub const OFFER_INPUT: usize = Self::input(PartialRepaymentInput::Offer);

    pub const fn input(input: PartialRepaymentInput) -> usize {
        input.index() as usize
    }

    pub const fn output(output: PartialRepaymentOutput) -> usize {
        output.index() as usize
    }
}

/// A final repayment transaction and the finalized vault it pays into.
pub struct FinalRepayment {
    pub tx: FinalTransaction,
    pub vault: LenderPrincipalVault,
}

impl FinalRepayment {
    pub const OFFER_INPUT: usize = Self::input(FinalRepaymentInput::Offer);

    pub const fn input(input: FinalRepaymentInput) -> usize {
        input.index() as usize
    }

    pub const fn output(output: FinalRepaymentOutput) -> usize {
        output.index() as usize
    }
}

/// A lender liquidation transaction and the vault it leaves, `None` when the offer had no vault or
/// the vault closes.
pub struct LenderLiquidation {
    pub tx: FinalTransaction,
    pub vault: Option<LenderPrincipalVault>,
}

impl LenderLiquidation {
    pub const OFFER_INPUT: usize = Self::input(LenderLiquidationInput::Offer);

    pub const fn input(input: LenderLiquidationInput) -> usize {
        input.index() as usize
    }

    pub const fn output(output: LenderLiquidationOutput) -> usize {
        output.index() as usize
    }
}

/// A third-party liquidation transaction and the finalized vault it pays into.
pub struct ThirdPartyLiquidation {
    pub tx: FinalTransaction,
    pub vault: LenderPrincipalVault,
}

impl ThirdPartyLiquidation {
    pub const OFFER_INPUT: usize = Self::input(ThirdPartyLiquidationInput::Offer);

    pub const fn input(input: ThirdPartyLiquidationInput) -> usize {
        input.index() as usize
    }

    pub const fn output(output: ThirdPartyLiquidationOutput) -> usize {
        output.index() as usize
    }
}

/// An accepted offer on the chain: the offer UTXO with the collateral under its ScriptAuth and,
/// once a repayment created it, the vault the repayments go into.
pub struct ActiveFixture {
    pub oracle: Oracle,
    pub assets: Assets,
    pub offer: LendingOffer,
    pub utxos: ActiveOfferUtxos,
    pub vault: Option<(LenderPrincipalVault, UTXO)>,
}

impl ActiveFixture {
    /// Creates an offer of `creator` and accepts it at the acceptance time.
    pub fn deploy(context: &TestContext, creator: Creator) -> anyhow::Result<Self> {
        Self::deploy_with_rates(context, creator, Rates::default())
    }

    /// Like [`Self::deploy`], with the protocol taking `rates`.
    pub fn deploy_with_rates(
        context: &TestContext,
        creator: Creator,
        rates: Rates,
    ) -> anyhow::Result<Self> {
        let pending = PendingFixture::deploy_with_rates(context, creator, rates)?;
        let accept = pending.accept(
            context,
            valid_price(&pending.oracle, ACCEPTANCE_TIME),
            ACCEPTANCE_TIME,
        )?;

        Self::accepted(context, pending, accept)
    }

    /// Broadcasts `accept` of the `pending` offer and moves to the active offer.
    pub fn accepted(
        context: &TestContext,
        pending: PendingFixture,
        accept: Accept,
    ) -> anyhow::Result<Self> {
        let txid = chain::broadcast(context, &accept.tx)?;

        Ok(Self {
            utxos: active_utxos(context, txid, &accept.next)?,
            oracle: pending.oracle,
            assets: pending.assets,
            offer: accept.next,
            vault: None,
        })
    }

    /// Like [`Self::deploy`], with a vault that a partial repayment of half the principal,
    /// unlocking `collateral_to_unlock`, created 5 days after the acceptance.
    pub fn deploy_with_vault(
        context: &TestContext,
        creator: Creator,
        collateral_to_unlock: u64,
    ) -> anyhow::Result<Self> {
        Self::deploy(context, creator)?.with_vault(context, collateral_to_unlock)
    }

    /// The same offer with a vault that a partial repayment of half the principal, unlocking
    /// `collateral_to_unlock`, created 5 days after the acceptance.
    pub fn with_vault(
        mut self,
        context: &TestContext,
        collateral_to_unlock: u64,
    ) -> anyhow::Result<Self> {
        let time = ACCEPTANCE_TIME + 5 * DAY;

        let repayment = self.partial_repayment(
            context,
            valid_price(&self.oracle, time),
            time,
            PartialRepaymentAmounts {
                principal_to_repay: PRINCIPAL_AMOUNT / 2,
                collateral_to_unlock,
            },
        )?;
        self.apply(context, repayment)?;

        Ok(self)
    }

    /// The storage of the vault the transaction spends, `None` while the offer has no vault.
    pub fn current_vault(&self) -> Option<LenderPrincipalVaultStorage> {
        self.vault.as_ref().map(|(vault, _)| vault.get_storage())
    }

    /// The borrower repays `amounts` at `now` with `price`, spending a new Tick and Verifier.
    ///
    /// The payment creates the vault when the offer has none, and is supplied to the vault
    /// otherwise. The unlocked collateral goes to the borrower.
    pub fn partial_repayment(
        &self,
        context: &TestContext,
        price: PriceWitness,
        now: u64,
        amounts: PartialRepaymentAmounts,
    ) -> anyhow::Result<Repayment> {
        let tick = self.oracle.tick(context, now)?;
        let verifier = self.oracle.verifier(context)?;
        let signer_script = chain::signer_script(context);

        let mut tx = FinalTransaction::new();

        // Inputs: the borrower NFT, the offer and its collateral, the Tick and the Verifier
        spend_signer_utxo(
            &mut tx,
            &chain::signer_utxo(context, self.assets.borrower_nft)?,
        );
        let (next, payment) = self.offer.attach_partial_repayment(
            &mut tx,
            self.utxos.clone(),
            price,
            now,
            amounts,
            self.current_vault(),
        )?;
        spend_signer_utxo(&mut tx, &tick);
        self.oracle.attach_verifier(&mut tx, verifier);

        // Outputs: the borrower NFT kept, the offer and its collateral, the Tick and the Verifier
        // burned
        tx.add_output(PartialOutput::new(
            signer_script.clone(),
            NFT_AMOUNT,
            self.assets.borrower_nft,
        ));
        next.attach_creation(&mut tx)?;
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

        // The vault, the last input and output of the path
        let vault = self.attach_vault_payment(
            &mut tx,
            payment,
            AuthTransfer {
                input_index: PartialRepaymentInput::Offer.index(),
                output_index: PartialRepaymentOutput::Offer.index(),
            },
        )?;

        // The unlocked collateral to the borrower, then the payment
        if amounts.collateral_to_unlock > 0 {
            tx.add_output(PartialOutput::new(
                signer_script,
                amounts.collateral_to_unlock,
                self.assets.collateral,
            ));
        }
        pay_in(
            &mut tx,
            &chain::largest_signer_utxo(context, self.assets.principal)?,
            payment.payment_amount,
        );

        Ok(Repayment { tx, next, vault })
    }

    /// The borrower repays the whole debt at `now`, spending a new Tick, and takes the collateral
    /// back. The payment creates the vault finalized when the offer has none, and is supplied to
    /// the vault, which it finalizes, otherwise.
    pub fn final_repayment(
        &self,
        context: &TestContext,
        now: u64,
    ) -> anyhow::Result<FinalRepayment> {
        let tick = self.oracle.tick(context, now)?;

        let mut tx = FinalTransaction::new();

        // Inputs: the borrower NFT, the offer and its collateral, the Tick
        spend_signer_utxo(
            &mut tx,
            &chain::signer_utxo(context, self.assets.borrower_nft)?,
        );
        let payment = self.offer.attach_final_repayment(
            &mut tx,
            self.utxos.clone(),
            now,
            self.current_vault(),
        )?;
        spend_signer_utxo(&mut tx, &tick);

        // Outputs: the borrower NFT, the offer and the Tick burned
        for (amount, asset) in [
            (NFT_AMOUNT, self.assets.borrower_nft),
            (NFT_AMOUNT, self.assets.lending_offer),
            (now, self.oracle.tick_asset()),
        ] {
            tx.add_output(PartialOutput::new(chain::burn_script(), amount, asset));
        }

        // The vault, the last input and output of the path
        let vault = self.attach_vault_payment(
            &mut tx,
            payment,
            AuthTransfer {
                input_index: FinalRepaymentInput::Offer.index(),
                output_index: FinalRepaymentOutput::Offer.index(),
            },
        )?;

        // The collateral back to the borrower, then the payment
        tx.add_output(PartialOutput::new(
            chain::signer_script(context),
            self.utxos.collateral.explicit_amount(),
            self.assets.collateral,
        ));
        pay_in(
            &mut tx,
            &chain::largest_signer_utxo(context, self.assets.principal)?,
            payment.payment_amount,
        );

        Ok(FinalRepayment { tx, vault })
    }

    /// The lender takes the collateral at `now`, spending a new Tick, and, when the offer has a
    /// vault, its share of the vault.
    pub fn lender_liquidation(
        &self,
        context: &TestContext,
        now: u64,
    ) -> anyhow::Result<LenderLiquidation> {
        let tick = self.oracle.tick(context, now)?;
        let signer_script = chain::signer_script(context);

        let mut tx = FinalTransaction::new();

        // Inputs: the lender NFT, the offer and its collateral, the Tick
        spend_signer_utxo(
            &mut tx,
            &chain::signer_utxo(context, self.assets.lender_nft)?,
        );
        self.offer
            .attach_lender_liquidation(&mut tx, self.utxos.clone(), self.current_vault());
        spend_signer_utxo(&mut tx, &tick);

        // Outputs: the lender NFT, the offer and the Tick burned
        for (amount, asset) in [
            (NFT_AMOUNT, self.assets.lender_nft),
            (NFT_AMOUNT, self.assets.lending_offer),
            (now, self.oracle.tick_asset()),
        ] {
            tx.add_output(PartialOutput::new(chain::burn_script(), amount, asset));
        }

        // The vault pays out the lender's share and stays with the protocol fee, if any
        let vault = match &self.vault {
            None => None,
            Some((vault, utxo)) => {
                let shares = vault.available_lender_shares()?;
                let next = vault.attach_liquidation_withdrawal(
                    &mut tx,
                    utxo.clone(),
                    AuthTransfer {
                        input_index: LenderLiquidationInput::Offer.index(),
                        output_index: LenderLiquidationOutput::Offer.index(),
                    },
                    AuthTransfer {
                        input_index: LenderLiquidationInput::LenderNft.index(),
                        output_index: LenderLiquidationOutput::LenderNft.index(),
                    },
                )?;
                tx.add_output(PartialOutput::new(
                    signer_script.clone(),
                    shares,
                    self.assets.principal,
                ));

                next
            }
        };

        // The collateral to the lender
        tx.add_output(PartialOutput::new(
            signer_script,
            self.utxos.collateral.explicit_amount(),
            self.assets.collateral,
        ));

        Ok(LenderLiquidation { tx, vault })
    }

    /// The signer, as a third party, repays the whole debt at `now` with `price`, spending a new
    /// Tick and Verifier, and takes the collateral less the liquidation fee, which goes to the
    /// protocol harvester.
    pub fn third_party_liquidation(
        &self,
        context: &TestContext,
        price: PriceWitness,
        now: u64,
    ) -> anyhow::Result<ThirdPartyLiquidation> {
        let tick = self.oracle.tick(context, now)?;
        let verifier = self.oracle.verifier(context)?;
        let fee = self.offer.liquidation_collateral_fee()?;

        let mut tx = FinalTransaction::new();

        // Inputs: the offer and its collateral, the Tick and the Verifier
        let payment = self.offer.attach_third_party_liquidation(
            &mut tx,
            self.utxos.clone(),
            price,
            now,
            self.current_vault(),
        )?;
        spend_signer_utxo(&mut tx, &tick);
        self.oracle.attach_verifier(&mut tx, verifier);

        // Outputs: the offer, the Tick and the Verifier burned
        for (amount, asset) in [
            (NFT_AMOUNT, self.assets.lending_offer),
            (now, self.oracle.tick_asset()),
            (1, self.oracle.verifier_asset()),
        ] {
            tx.add_output(PartialOutput::new(chain::burn_script(), amount, asset));
        }

        // The vault takes the whole debt
        let vault = self.attach_vault_payment(
            &mut tx,
            payment,
            AuthTransfer {
                input_index: ThirdPartyLiquidationInput::Offer.index(),
                output_index: ThirdPartyLiquidationOutput::Offer.index(),
            },
        )?;

        // The liquidation fee to the protocol harvester, the rest of the collateral to the
        // liquidator, then the payment
        if fee > 0 {
            tx.add_output(PartialOutput::new(
                self.offer.harvester_auth().get_script_pubkey(),
                fee,
                self.assets.collateral,
            ));
        }
        tx.add_output(PartialOutput::new(
            chain::signer_script(context),
            self.utxos.collateral.explicit_amount() - fee,
            self.assets.collateral,
        ));
        pay_in(
            &mut tx,
            &chain::largest_signer_utxo(context, self.assets.principal)?,
            payment.payment_amount,
        );

        Ok(ThirdPartyLiquidation { tx, vault })
    }

    /// Adds the vault that `payment` goes into: a new one when the offer has no vault, created
    /// holding the payment, or the current one, spent to supply it while `offer` moves the offer
    /// NFT.
    fn attach_vault_payment(
        &self,
        tx: &mut FinalTransaction,
        payment: VaultPayment,
        offer: AuthTransfer,
    ) -> anyhow::Result<LenderPrincipalVault> {
        let Some((vault, utxo)) = &self.vault else {
            let vault = LenderPrincipalVault::new(
                self.offer.get_parameters().vault_parameters,
                payment.funded_vault(None, self.assets.lender_nft, self.assets.lending_offer)?,
                *self.offer.get_network(),
            );
            vault.attach_creation(tx, payment.payment_amount);

            return Ok(vault);
        };

        Ok(vault.attach_supply(
            tx,
            utxo.clone(),
            offer,
            payment.payment_amount,
            payment.interest_paid,
            payment.is_finalized_after,
        )?)
    }

    /// Broadcasts `repayment` and moves to the offer and the vault after it.
    pub fn apply(&mut self, context: &TestContext, repayment: Repayment) -> anyhow::Result<()> {
        let txid = chain::broadcast(context, &repayment.tx)?;

        let vault_utxo =
            chain::output_of(context, txid, &repayment.vault.get_script_pubkey(), |_| {
                true
            })?;

        self.utxos = active_utxos(context, txid, &repayment.next)?;
        self.vault = Some((repayment.vault, vault_utxo));
        self.offer = repayment.next;

        Ok(())
    }
}

/// A valid price at `now`.
pub fn valid_price(oracle: &Oracle, now: u64) -> PriceWitness {
    oracle.price(PRICE, DECIMALS, now + PRICE_VALIDITY)
}

/// Replaces the witness of the offer `offer` spent at `input` with one that takes `branch`.
pub fn offer_branch(
    tx: &mut FinalTransaction,
    input: usize,
    offer: &LendingOffer,
    branch: LendingOfferWitnessBranch,
) {
    let program_input = tx.inputs_mut()[input]
        .program_input
        .as_mut()
        .unwrap_or_else(|| panic!("input {input} runs no program"));

    program_input.witness = branch.build_witness(&offer.get_storage()).into();
}

/// The UTXOs of `offer` that `txid` created.
fn active_utxos(
    context: &TestContext,
    txid: Txid,
    offer: &LendingOffer,
) -> anyhow::Result<ActiveOfferUtxos> {
    Ok(ActiveOfferUtxos {
        offer: chain::output_of(context, txid, &offer.get_script_pubkey(), |_| true)?,
        collateral: chain::output_of(
            context,
            txid,
            &offer.script_auth().get_script_pubkey(),
            |_| true,
        )?,
    })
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
