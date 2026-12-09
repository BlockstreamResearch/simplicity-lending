use simplex::program::Program;
use simplex::provider::SimplicityNetwork;
use simplex::simplicityhl::elements::{AssetId, Script};
use simplex::transaction::partial_input::{IssuanceDetails, IssuanceInput};
use simplex::transaction::{FinalTransaction, NativeSignature, PartialInput, PartialOutput, UTXO};

use crate::artifacts::contracts::account::lending_account::LendingAccountProgram;
use crate::lending_account::{
    AssetContractKind, LendingAccountError, LendingAccountParameters, LendingAccountWitnessBranch,
    OfferMetadata, asset_contract_hash,
};
use crate::lending_offer::{
    LendingOffer, LendingOfferError, LendingOfferStorage, OfferParties, OfferTerms,
};
use crate::utils::program::program_input;

/// The UTXOs an offer creation spends, in the order of the layout.
#[derive(Debug, Clone)]
pub struct OfferCreationUtxos {
    /// One unit of the account asset, which proves the owner of the account.
    pub account_auth: UTXO,
    /// The lending account itself.
    pub account: UTXO,
    /// Any UTXO of the owner. It issues the offer asset, and it can also fund the locked asset.
    pub funding: UTXO,
}

/// A pending offer the account created.
pub struct CreatedOffer {
    /// The transaction with every input and output of the layout, see
    /// [`layout`](crate::lending_account::layout). The caller adds the inputs that fund the locked
    /// asset beyond [`OfferCreationUtxos::funding`], the change and the fee.
    pub transaction: FinalTransaction,
    /// The offer, whose asset is [`LendingOffer::get_lending_offer_asset_id`].
    pub offer: LendingOffer,
    /// The NFT of the account owner: the borrower NFT of a borrower offer and the lender NFT of a
    /// lender offer.
    pub creator_nft_asset_id: AssetId,
    /// The NFT the counterparty gets on acceptance.
    pub counterparty_nft_asset_id: AssetId,
}

/// The lending account of one user: the UTXO that holds one unit of the account asset under the
/// LendingAccount program. The other unit of the asset is the account auth, which the user keeps
/// and spends next to the account to create offers.
///
/// Every account of a deployment has the same script; the asset tells them apart.
pub struct LendingAccount {
    program: Program,
    /// The LendingOffer program of the offers the account creates, without storage.
    lending_offer_program: Program,
    parameters: LendingAccountParameters,
    account_asset_id: AssetId,
    asset_domain: Option<String>,
    network: SimplicityNetwork,
}

impl LendingAccount {
    /// The amount of the account asset that the account and the account auth each hold.
    pub const ACCOUNT_AMOUNT: u64 = 1;

    /// The inputs of the owner spend P2WPKH outputs, which the signer signs.
    const OWNER_SIGNATURE: Option<NativeSignature> = Some(NativeSignature::Ecdsa);

    /// The account whose UTXO holds the `account_asset_id` asset. Its issuances commit to the
    /// asset contracts of the issuer `asset_domain`, see [`asset_contract_hash`].
    #[must_use]
    pub fn new(
        parameters: LendingAccountParameters,
        account_asset_id: AssetId,
        asset_domain: Option<String>,
        network: SimplicityNetwork,
    ) -> Self {
        let lending_offer_program = LendingOffer::program(&parameters.offer_parameters);
        let arguments = parameters.build_arguments(lending_offer_program.get_tapleaf_hash());

        Self {
            program: LendingAccountProgram::new(arguments).as_ref().clone(),
            lending_offer_program,
            parameters,
            account_asset_id,
            asset_domain,
            network,
        }
    }

    #[must_use]
    pub fn get_script_pubkey(&self) -> Script {
        self.program.get_script_pubkey(&self.network)
    }

    #[must_use]
    pub fn get_script_hash(&self) -> [u8; 32] {
        self.program.get_script_hash(&self.network)
    }

    #[must_use]
    pub fn get_network(&self) -> &SimplicityNetwork {
        &self.network
    }

    #[must_use]
    pub fn get_parameters(&self) -> LendingAccountParameters {
        self.parameters
    }

    #[must_use]
    pub fn get_account_asset_id(&self) -> AssetId {
        self.account_asset_id
    }

    #[must_use]
    pub fn get_asset_domain(&self) -> Option<&str> {
        self.asset_domain.as_deref()
    }

    // Outputs

    /// Spends `funding` to issue a new account asset, see
    /// [`layout`](crate::lending_account::layout): one unit goes to the account auth under
    /// `auth_script` and one to the new account. Returns the new account.
    pub fn attach_issuance(
        ft: &mut FinalTransaction,
        parameters: LendingAccountParameters,
        funding: UTXO,
        auth_script: Script,
        asset_domain: Option<String>,
        network: SimplicityNetwork,
    ) -> Self {
        let issuance = issuance(
            asset_domain.as_deref(),
            AssetContractKind::Account,
            &funding,
            2 * Self::ACCOUNT_AMOUNT,
        );
        let account_asset =
            ft.add_issuance_input(PartialInput::new(funding), issuance, Self::OWNER_SIGNATURE);

        let account = Self::new(parameters, account_asset.asset_id, asset_domain, network);

        ft.add_output(PartialOutput::new(
            auth_script,
            Self::ACCOUNT_AMOUNT,
            account.account_asset_id,
        ));
        account.attach_creation(ft);

        account
    }

    /// Adds the account output.
    pub fn attach_creation(&self, ft: &mut FinalTransaction) {
        ft.add_output(PartialOutput::new(
            self.get_script_pubkey(),
            Self::ACCOUNT_AMOUNT,
            self.account_asset_id,
        ));
    }

    // Spending paths

    /// Spends `utxos` to create a pending offer with `terms` of `terms.offer_type`. The account
    /// auth and the creator NFT go to `owner_script`.
    ///
    /// The layout fixes every position the path uses, so this starts the transaction, see
    /// [`CreatedOffer::transaction`].
    ///
    /// # Errors
    /// Returns an error if the account has the same collateral and principal asset or
    /// [`OfferTerms::check_creation`] rejects `terms`.
    pub fn create_offer(
        &self,
        utxos: OfferCreationUtxos,
        terms: OfferTerms,
        owner_script: Script,
    ) -> Result<CreatedOffer, LendingAccountError> {
        if self.parameters.collateral_asset_id() == self.parameters.principal_asset_id() {
            return Err(LendingAccountError::SameCollateralAndPrincipal);
        }

        terms.check_creation()?;

        Ok(self.create_offer_unchecked(utxos, terms, owner_script)?)
    }

    /// As [`Self::create_offer`], without checking the assets of the account and `terms`. The
    /// contract rejects the transaction where those checks fail, which is what this builds it
    /// for.
    ///
    /// # Errors
    /// Returns [`LendingOfferError::AccountingOverflow`] if the offer state is inconsistent.
    pub fn create_offer_unchecked(
        &self,
        utxos: OfferCreationUtxos,
        terms: OfferTerms,
        owner_script: Script,
    ) -> Result<CreatedOffer, LendingOfferError> {
        let mut ft = FinalTransaction::new();
        let offer_type = terms.offer_type;

        let creator_nft = self.add_nft_issuance_input(
            &mut ft,
            utxos.account_auth,
            AssetContractKind::creator_nft(offer_type),
            None,
        );
        let counterparty_nft = self.add_nft_issuance_input(
            &mut ft,
            utxos.account,
            AssetContractKind::counterparty_nft(offer_type),
            Some(LendingAccountWitnessBranch::from(&terms)),
        );
        let offer_asset =
            self.add_nft_issuance_input(&mut ft, utxos.funding, AssetContractKind::Offer, None);

        let offer = LendingOffer::with_program(
            self.lending_offer_program.clone(),
            self.parameters.offer_parameters,
            LendingOfferStorage::pending(
                terms,
                OfferParties::from_roles(
                    offer_type,
                    creator_nft.asset_id,
                    counterparty_nft.asset_id,
                ),
            ),
            offer_asset.asset_id,
            self.network,
        );
        let script_auth = offer.script_auth();
        let metadata = OfferMetadata::new(self.lending_offer_program.get_tapleaf_hash(), &terms);

        ft.add_output(PartialOutput::new(
            owner_script.clone(),
            Self::ACCOUNT_AMOUNT,
            self.account_asset_id,
        ));
        self.attach_creation(&mut ft);
        ft.add_output(PartialOutput::new(owner_script, 1, creator_nft.asset_id));
        script_auth.attach_creation(&mut ft, 1, counterparty_nft.asset_id);
        script_auth.attach_creation(
            &mut ft,
            terms.locked_amount(),
            self.parameters.locked_asset_id(offer_type),
        );
        offer.attach_creation(&mut ft)?;
        ft.add_output(PartialOutput::new(
            metadata.script(),
            0,
            self.network.policy_asset(),
        ));

        Ok(CreatedOffer {
            transaction: ft,
            offer,
            creator_nft_asset_id: creator_nft.asset_id,
            counterparty_nft_asset_id: counterparty_nft.asset_id,
        })
    }

    /// Adds an input that spends `utxo` and issues one `kind` NFT: the account input when
    /// `branch` is set, an input of the owner otherwise.
    fn add_nft_issuance_input(
        &self,
        ft: &mut FinalTransaction,
        utxo: UTXO,
        kind: AssetContractKind,
        branch: Option<LendingAccountWitnessBranch>,
    ) -> IssuanceDetails {
        let issuance = issuance(self.get_asset_domain(), kind, &utxo, 1);
        let input = PartialInput::new(utxo);

        match branch {
            Some(branch) => ft.add_program_issuance_input(
                input,
                program_input(&self.program, branch.build_witness()),
                issuance,
                None,
            ),
            None => ft.add_issuance_input(input, issuance, Self::OWNER_SIGNATURE),
        }
    }
}

/// A new issuance of `amount` of a `kind` asset without reissuance tokens by the input that spends
/// `utxo`.
fn issuance(
    asset_domain: Option<&str>,
    kind: AssetContractKind,
    utxo: &UTXO,
    amount: u64,
) -> IssuanceInput {
    let contract_hash = asset_contract_hash(asset_domain, kind, &utxo.outpoint);

    IssuanceInput::new_issuance(amount, 0, contract_hash.to_byte_array())
}
