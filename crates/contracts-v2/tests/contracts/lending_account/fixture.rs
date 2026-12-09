use simplex::TestContext;
use simplex::provider::SimplicityNetwork;
use simplex::simplicityhl::elements::{AssetId, Txid};
use simplex::transaction::partial_input::IssuanceInput;
use simplex::transaction::{
    FinalTransaction, NativeSignature, PartialInput, PartialOutput, RequiredSignature, UTXO,
};

use lending_contracts_v2::artifacts::contracts::account::lending_account::derived_lending_account::LendingAccountArguments;
use lending_contracts_v2::lender_principal_vault::LenderPrincipalVaultParameters;
use lending_contracts_v2::lending_account::layout::{OfferCreationInput, OfferCreationOutput};
use lending_contracts_v2::lending_account::{
    CreatedOffer, LendingAccount, LendingAccountParameters, OfferCreationUtxos,
};
use lending_contracts_v2::lending_offer::{
    LendingOffer, LendingOfferParameters, OfferTerms, OfferType, PendingOfferUtxos,
};

use crate::lending_offer::fixture::{
    Assets, COLLATERAL_AMOUNT, INTEREST_RATE, LIQUIDATION_LOAN_TO_VALUE, OFFER_DURATION,
    PRINCIPAL_AMOUNT, PendingFixture, Rates,
};
use crate::support::chain;
use crate::support::fuzz;
use crate::support::oracle::{Oracle, PRICE_FEED_ID};

/// The principal and the collateral the signer holds to create offers with.
const ASSET_SUPPLY: u64 = 1_000_000_000_000;
const MIN_VAULT_BALANCE: u64 = 1_000;
const NFT_AMOUNT: u64 = 1;

/// The terms of an offer of `offer_type`, the ones the offer fixture accepts and repays.
pub fn terms(offer_type: OfferType) -> OfferTerms {
    OfferTerms {
        offer_type,
        collateral_amount: COLLATERAL_AMOUNT,
        principal_amount: PRINCIPAL_AMOUNT,
        offer_duration: OFFER_DURATION,
        interest_rate: INTEREST_RATE,
        liquidation_loan_to_value: LIQUIDATION_LOAN_TO_VALUE,
    }
}

/// The parameters of a deployment with the `collateral` and `principal` assets.
fn parameters(
    collateral: AssetId,
    principal: AssetId,
    harvester: AssetId,
    tick: AssetId,
    verifier: AssetId,
) -> LendingAccountParameters {
    let rates = Rates::default();

    LendingAccountParameters {
        offer_parameters: LendingOfferParameters {
            vault_parameters: LenderPrincipalVaultParameters {
                principal_asset_id: principal,
                protocol_harvester_asset_id: harvester,
                protocol_fee_rate: rates.protocol_fee,
                min_vault_balance: MIN_VAULT_BALANCE,
            },
            collateral_asset_id: collateral,
            tick_utxo_asset_id: tick,
            verifier_utxo_asset_id: verifier,
            price_feed_id: PRICE_FEED_ID,
            liquidation_collateral_fee_rate: rates.liquidation_collateral_fee,
        },
    }
}

/// The units of the account asset the account auth and the account hold. The SDK issues one
/// each, but the contract does not check the issuance, so anyone can issue more.
#[derive(Debug, Clone, Copy)]
pub struct Supply {
    pub account_auth: u64,
    pub account: u64,
}

/// An offer creation transaction and the pending offer it creates.
pub struct Creation {
    pub tx: FinalTransaction,
    pub terms: OfferTerms,
    pub offer: LendingOffer,
    pub creator_nft: AssetId,
    pub counterparty_nft: AssetId,
}

impl Creation {
    pub const ACCOUNT_INPUT: usize = Self::input(OfferCreationInput::LendingAccount);

    pub const fn input(input: OfferCreationInput) -> usize {
        input.index() as usize
    }

    pub const fn output(output: OfferCreationOutput) -> usize {
        output.index() as usize
    }

    fn new(created: CreatedOffer, terms: OfferTerms) -> Self {
        Self {
            tx: created.transaction,
            terms,
            offer: created.offer,
            creator_nft: created.creator_nft_asset_id,
            counterparty_nft: created.counterparty_nft_asset_id,
        }
    }
}

/// A lending account on the chain: the account and its auth, both held by the default signer,
/// and the assets and the oracle of its deployment.
pub struct Fixture {
    pub oracle: Oracle,
    pub collateral: AssetId,
    pub principal: AssetId,
    pub harvester: AssetId,
    pub account: LendingAccount,
    pub account_auth_utxo: UTXO,
    pub account_utxo: UTXO,
}

impl Fixture {
    /// Issues the assets and a new account through the SDK.
    pub fn deploy(context: &TestContext) -> anyhow::Result<Self> {
        Self::deploy_with(context, false, None)
    }

    /// Like [`Self::deploy`], with the account asset issued by hand in `supply`.
    pub fn deploy_with_supply(context: &TestContext, supply: Supply) -> anyhow::Result<Self> {
        Self::deploy_with(context, false, Some(supply))
    }

    /// Like [`Self::deploy`], with the principal also as the collateral. The SDK creates no offer
    /// of such an account.
    pub fn deploy_with_same_assets(context: &TestContext) -> anyhow::Result<Self> {
        Self::deploy_with(context, true, None)
    }

    fn deploy_with(
        context: &TestContext,
        same_assets: bool,
        supply: Option<Supply>,
    ) -> anyhow::Result<Self> {
        let network = *context.get_network();
        let oracle = Oracle::deploy(context)?;
        let principal = chain::issue_asset(context, ASSET_SUPPLY)?;
        let collateral = match same_assets {
            true => principal,
            false => chain::issue_asset(context, ASSET_SUPPLY)?,
        };
        let harvester = chain::issue_asset(context, NFT_AMOUNT)?;
        let parameters = parameters(
            collateral,
            principal,
            harvester,
            oracle.tick_asset(),
            oracle.verifier_asset(),
        );

        let funding = chain::signer_utxo(context, network.policy_asset())?;
        let signer_script = chain::signer_script(context);
        let mut ft = FinalTransaction::new();

        let account = match supply {
            None => LendingAccount::attach_issuance(
                &mut ft,
                parameters,
                funding,
                signer_script.clone(),
                None,
                network,
            ),
            Some(supply) => {
                let issuance = ft.add_issuance_input(
                    PartialInput::new(funding),
                    IssuanceInput::new_issuance(supply.account_auth + supply.account, 0, [0; 32]),
                    Some(NativeSignature::Ecdsa),
                );
                let account = LendingAccount::new(parameters, issuance.asset_id, None, network);

                ft.add_output(PartialOutput::new(
                    signer_script.clone(),
                    supply.account_auth,
                    issuance.asset_id,
                ));
                ft.add_output(PartialOutput::new(
                    account.get_script_pubkey(),
                    supply.account,
                    issuance.asset_id,
                ));

                account
            }
        };

        let txid = chain::broadcast(context, &ft)?;
        let (account_auth_utxo, account_utxo) = account_utxos(context, &account, txid)?;

        Ok(Self {
            oracle,
            collateral,
            principal,
            harvester,
            account,
            account_auth_utxo,
            account_utxo,
        })
    }

    /// The account creates an offer of `offer_type` with the default [`terms`].
    pub fn creation(
        &self,
        context: &TestContext,
        offer_type: OfferType,
    ) -> anyhow::Result<Creation> {
        self.creation_with_terms(context, terms(offer_type))
    }

    /// The account creates an offer with `terms`, funding the offer asset and the locked asset
    /// from one UTXO of the locked asset, with the change back to the signer after the layout.
    pub fn creation_with_terms(
        &self,
        context: &TestContext,
        terms: OfferTerms,
    ) -> anyhow::Result<Creation> {
        let funding = self.locked_funding(context, terms)?;

        let created = self.account.create_offer(
            self.utxos(funding.clone()),
            terms,
            chain::signer_script(context),
        )?;

        Ok(self.with_change(context, Creation::new(created, terms), &funding))
    }

    /// Like [`Self::creation_with_terms`], without the checks of the SDK, for transactions the
    /// contract rejects.
    pub fn creation_unchecked(
        &self,
        context: &TestContext,
        terms: OfferTerms,
    ) -> anyhow::Result<Creation> {
        let funding = self.locked_funding(context, terms)?;

        let created = self.account.create_offer_unchecked(
            self.utxos(funding.clone()),
            terms,
            chain::signer_script(context),
        )?;

        Ok(self.with_change(context, Creation::new(created, terms), &funding))
    }

    /// Like [`Self::creation`], with `utxos` edited. The caller keeps the transaction balanced.
    pub fn creation_with_utxos(
        &self,
        context: &TestContext,
        offer_type: OfferType,
        edit: impl FnOnce(&mut OfferCreationUtxos),
    ) -> anyhow::Result<Creation> {
        let terms = terms(offer_type);
        let funding = self.locked_funding(context, terms)?;
        let mut utxos = self.utxos(funding.clone());
        edit(&mut utxos);

        let created = self
            .account
            .create_offer(utxos, terms, chain::signer_script(context))?;

        Ok(self.with_change(context, Creation::new(created, terms), &funding))
    }

    /// Like [`Self::creation`], with a UTXO of the policy asset as the funding input, which only
    /// issues the offer asset. The locked asset comes from another input after the layout.
    pub fn creation_with_more_funding(
        &self,
        context: &TestContext,
        offer_type: OfferType,
    ) -> anyhow::Result<Creation> {
        let terms = terms(offer_type);
        let funding = chain::fund_signer(context, 10_000)?;

        let created =
            self.account
                .create_offer(self.utxos(funding), terms, chain::signer_script(context))?;
        let creation = Creation::new(created, terms);
        let locked = self.locked_funding(context, terms)?;

        Ok(self.with_change(context, creation, &locked))
    }

    /// Broadcasts `creation` and moves the account to the UTXOs it recreates.
    pub fn create(&mut self, context: &TestContext, creation: &Creation) -> anyhow::Result<Txid> {
        let txid = chain::broadcast(context, &creation.tx)?;
        (self.account_auth_utxo, self.account_utxo) = account_utxos(context, &self.account, txid)?;

        Ok(txid)
    }

    /// The offer `creation` created in `txid`, as the offer fixture takes it.
    pub fn into_pending(
        self,
        context: &TestContext,
        creation: Creation,
        txid: Txid,
    ) -> anyhow::Result<PendingFixture> {
        let offer_type = creation.terms.offer_type;
        let (lender_nft, borrower_nft) = match offer_type {
            OfferType::Borrower => (creation.counterparty_nft, creation.creator_nft),
            OfferType::Lender => (creation.creator_nft, creation.counterparty_nft),
        };
        let locked_asset = self.locked_asset(offer_type);
        let script_auth = creation.offer.script_auth().get_script_pubkey();

        let utxos = PendingOfferUtxos {
            offer: chain::output_of(context, txid, &creation.offer.get_script_pubkey(), |_| true)?,
            counterparty_nft: chain::output_of(context, txid, &script_auth, |utxo| {
                utxo.explicit_asset() == creation.counterparty_nft
            })?,
            locked_asset: chain::output_of(context, txid, &script_auth, |utxo| {
                utxo.explicit_asset() == locked_asset
            })?,
        };

        Ok(PendingFixture {
            offer_type,
            oracle: self.oracle,
            assets: Assets {
                principal: self.principal,
                collateral: self.collateral,
                lending_offer: creation.offer.get_lending_offer_asset_id(),
                lender_nft,
                borrower_nft,
                harvester: self.harvester,
            },
            offer: creation.offer,
            utxos,
        })
    }

    /// The asset the creator of an offer of `offer_type` locks.
    pub fn locked_asset(&self, offer_type: OfferType) -> AssetId {
        self.account.get_parameters().locked_asset_id(offer_type)
    }

    /// The protocol asset an offer of `offer_type` does not lock.
    pub fn other_asset(&self, offer_type: OfferType) -> AssetId {
        match offer_type {
            OfferType::Borrower => self.principal,
            OfferType::Lender => self.collateral,
        }
    }

    fn utxos(&self, funding: UTXO) -> OfferCreationUtxos {
        OfferCreationUtxos {
            account_auth: self.account_auth_utxo.clone(),
            account: self.account_utxo.clone(),
            funding,
        }
    }

    /// The largest UTXO of the asset an offer with `terms` locks.
    fn locked_funding(&self, context: &TestContext, terms: OfferTerms) -> anyhow::Result<UTXO> {
        chain::largest_signer_utxo(context, self.locked_asset(terms.offer_type))
    }

    /// Pays the locked amount of `creation` from `funding`, spent at the funding input or added
    /// here, and sends the change back to the signer.
    fn with_change(
        &self,
        context: &TestContext,
        mut creation: Creation,
        funding: &UTXO,
    ) -> Creation {
        let spent = creation
            .tx
            .inputs()
            .iter()
            .any(|input| input.partial_input.outpoint == funding.outpoint);

        if !spent {
            creation.tx.add_input(
                PartialInput::new(funding.clone()),
                Some(NativeSignature::Ecdsa),
            );
        }

        let change = funding.explicit_amount() - creation.terms.locked_amount();

        if change > 0 {
            creation.tx.add_output(PartialOutput::new(
                chain::signer_script(context),
                change,
                funding.explicit_asset(),
            ));
        }

        creation
    }
}

/// The account auth and the account that `txid` created.
fn account_utxos(
    context: &TestContext,
    account: &LendingAccount,
    txid: Txid,
) -> anyhow::Result<(UTXO, UTXO)> {
    let asset = account.get_account_asset_id();
    let is_account_asset = |utxo: &UTXO| utxo.explicit_asset() == asset;

    Ok((
        chain::output_of(
            context,
            txid,
            &chain::signer_script(context),
            is_account_asset,
        )?,
        chain::output_of(
            context,
            txid,
            &account.get_script_pubkey(),
            is_account_asset,
        )?,
    ))
}

/// Off the chain, for fuzz templates: an account over UTXOs that do not exist and the offer of
/// `offer_type` it creates. Nobody signs the inputs of the owner.
pub fn fake_creation(network: SimplicityNetwork, offer_type: OfferType) -> Creation {
    let owner_script = fuzz::fake_script(1);
    let parameters = fake_parameters();
    let account_asset = fuzz::fake_asset(6);
    let account = LendingAccount::new(parameters, account_asset, None, network);
    let terms = terms(offer_type);

    let utxos = OfferCreationUtxos {
        account_auth: fuzz::fake_utxo(0, owner_script.clone(), 1, account_asset),
        account: fuzz::fake_utxo(1, account.get_script_pubkey(), 1, account_asset),
        funding: fuzz::fake_utxo(
            2,
            owner_script.clone(),
            terms.locked_amount(),
            parameters.locked_asset_id(offer_type),
        ),
    };

    let created = account
        .create_offer(utxos, terms, owner_script)
        .expect("the default terms are valid");
    let mut creation = Creation::new(created, terms);

    for input in creation.tx.inputs_mut() {
        if input.program_input.is_none() {
            input.required_sig = RequiredSignature::None;
        }
    }

    creation
}

/// The parameters of the account in [`fake_creation`].
fn fake_parameters() -> LendingAccountParameters {
    parameters(
        fuzz::fake_asset(1),
        fuzz::fake_asset(2),
        fuzz::fake_asset(3),
        fuzz::fake_asset(4),
        fuzz::fake_asset(5),
    )
}

/// The arguments of the account in [`fake_creation`].
pub fn fake_arguments() -> LendingAccountArguments {
    let parameters = fake_parameters();

    parameters
        .build_arguments(LendingOffer::program(&parameters.offer_parameters).get_tapleaf_hash())
}
