use simplex::program::Program;
use simplex::provider::SimplicityNetwork;
use simplex::simplicityhl::elements::{AssetId, Script};
use simplex::transaction::{FinalTransaction, PartialOutput, UTXO};

use crate::artifacts::contracts::offer::lending_offer::LendingOfferProgram;
use crate::asset_auth::{AssetAuth, AssetAuthStorage};
use crate::lender_principal_vault::LenderPrincipalVaultStorage;
use crate::lending_offer::{
    CollateralPrice, Debt, LendingOfferError, LendingOfferParameters, LendingOfferStorage,
    LendingOfferWitnessBranch, PriceWitness, VaultPayment, is_liquidatable,
};
use crate::script_auth::{ScriptAuth, ScriptAuthStorage};
use crate::utils::program::{attach_program_input, with_storage};
use crate::utils::rate::apply_rate;
use crate::utils::transaction::next_input_index;

/// What the borrower chooses in a partial repayment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PartialRepaymentAmounts {
    /// The payment, which covers the interest due first and then the principal.
    pub principal_to_repay: u64,
    pub collateral_to_unlock: u64,
}

/// The UTXOs a pending offer spends together: the offer, the counterparty NFT and the asset the
/// creator locked, both under the ScriptAuth of the offer.
#[derive(Debug, Clone)]
pub struct PendingOfferUtxos {
    pub offer: UTXO,
    pub counterparty_nft: UTXO,
    pub locked_asset: UTXO,
}

/// The UTXOs an active offer spends together: the offer and the collateral locked under its
/// ScriptAuth.
#[derive(Debug, Clone)]
pub struct ActiveOfferUtxos {
    pub offer: UTXO,
    pub collateral: UTXO,
}

/// The offer in one state.
///
/// Every spending path has fixed input and output positions, see
/// [`layout`](crate::lending_offer::layout). An `attach_*` method of a path adds the offer input
/// with its witness and, right after it, the inputs under the ScriptAuth of the offer: the
/// counterparty NFT and the locked asset of a pending offer, the collateral of an active one. The
/// caller adds the other inputs and outputs in the order of the path. A path that keeps the offer returns it
/// in the next state, whose [`attach_creation`](Self::attach_creation) adds its outputs.
pub struct LendingOffer {
    program: Program,
    parameters: LendingOfferParameters,
    storage: LendingOfferStorage,
    lending_offer_asset_id: AssetId,
    network: SimplicityNetwork,
}

impl LendingOffer {
    /// The offer with `storage` whose UTXO holds the `lending_offer_asset_id` NFT.
    #[must_use]
    pub fn new(
        parameters: LendingOfferParameters,
        storage: LendingOfferStorage,
        lending_offer_asset_id: AssetId,
        network: SimplicityNetwork,
    ) -> Self {
        Self::with_program(
            Self::program(&parameters),
            parameters,
            storage,
            lending_offer_asset_id,
            network,
        )
    }

    /// The LendingOffer program with `parameters`, without storage. It compiles on first use, and
    /// its clones share the compilation.
    #[must_use]
    pub fn program(parameters: &LendingOfferParameters) -> Program {
        LendingOfferProgram::new(parameters.build_arguments())
            .as_ref()
            .clone()
    }

    /// As [`Self::new`], with `program`, the [`Self::program`] of `parameters`, so the offer does
    /// not compile it again.
    #[must_use]
    pub fn with_program(
        program: Program,
        parameters: LendingOfferParameters,
        storage: LendingOfferStorage,
        lending_offer_asset_id: AssetId,
        network: SimplicityNetwork,
    ) -> Self {
        Self {
            program: with_storage(program, &storage),
            parameters,
            storage,
            lending_offer_asset_id,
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
    pub fn get_parameters(&self) -> LendingOfferParameters {
        self.parameters
    }

    #[must_use]
    pub fn get_storage(&self) -> LendingOfferStorage {
        self.storage
    }

    #[must_use]
    pub fn get_lending_offer_asset_id(&self) -> AssetId {
        self.lending_offer_asset_id
    }

    // Contracts around the offer

    /// The ScriptAuth that only this offer, in its current state, unlocks. It locks the
    /// counterparty NFT and the asset of a pending offer and the collateral of an active one.
    #[must_use]
    pub fn script_auth(&self) -> ScriptAuth {
        ScriptAuth::new(
            ScriptAuthStorage {
                auth_script_hash: self.get_script_hash(),
            },
            self.network,
        )
    }

    /// The AssetAuth of the borrower NFT, which receives the principal of an accepted borrower
    /// offer.
    #[must_use]
    pub fn borrower_auth(&self) -> AssetAuth {
        AssetAuth::new(
            AssetAuthStorage {
                auth_asset_id: self.storage.parties.borrower_asset_id,
            },
            self.network,
        )
    }

    /// The AssetAuth of the protocol harvester, which receives the liquidation fee.
    #[must_use]
    pub fn harvester_auth(&self) -> AssetAuth {
        AssetAuth::new(
            AssetAuthStorage {
                auth_asset_id: self.parameters.protocol_harvester_asset_id(),
            },
            self.network,
        )
    }

    // Values the paths check

    /// The debt at `now`.
    ///
    /// # Errors
    /// Returns an error if `now` is before the interest start time or the debt overflows.
    pub fn debt_at(&self, now: u64) -> Result<Debt, LendingOfferError> {
        self.storage.debt_at(now)
    }

    /// Whether a third party can liquidate the offer at `now` and `price`.
    ///
    /// # Errors
    /// Returns an error if `now` is before the interest start time or the state is inconsistent.
    pub fn is_liquidatable(
        &self,
        now: u64,
        price: CollateralPrice,
    ) -> Result<bool, LendingOfferError> {
        Ok(is_liquidatable(
            self.storage.terms.liquidation_loan_to_value,
            self.debt_at(now)?.current_debt,
            self.storage.locked_collateral()?,
            price,
        ))
    }

    /// The share of the locked collateral the protocol harvester takes on a third-party
    /// liquidation.
    ///
    /// # Errors
    /// Returns [`LendingOfferError::AccountingOverflow`] if the state is inconsistent.
    pub fn liquidation_collateral_fee(&self) -> Result<u64, LendingOfferError> {
        apply_rate(
            self.storage.locked_collateral()?,
            self.parameters.liquidation_collateral_fee_rate,
        )
        .ok_or(LendingOfferError::AccountingOverflow)
    }

    // Outputs

    /// Adds the offer output holding the offer NFT and, for an active offer, the output right
    /// after it that locks the collateral under the ScriptAuth of this offer.
    ///
    /// # Errors
    /// Returns [`LendingOfferError::AccountingOverflow`] if the state is inconsistent.
    pub fn attach_creation(&self, ft: &mut FinalTransaction) -> Result<(), LendingOfferError> {
        ft.add_output(PartialOutput::new(
            self.get_script_pubkey(),
            1,
            self.lending_offer_asset_id,
        ));

        if self.storage.state.is_active {
            self.script_auth().attach_creation(
                ft,
                self.storage.locked_collateral()?,
                self.parameters.collateral_asset_id,
            );
        }

        Ok(())
    }

    // Spending paths

    /// Spends `utxos` to accept the pending offer at `now` with the collateral `price`, and
    /// returns the active offer.
    pub fn attach_accept(
        &self,
        ft: &mut FinalTransaction,
        utxos: PendingOfferUtxos,
        price: PriceWitness,
        now: u64,
    ) -> Self {
        self.attach_pending_inputs(ft, utxos, &LendingOfferWitnessBranch::Accept { price });

        self.next(self.storage.with_acceptance(now))
    }

    /// Spends `utxos` to cancel the pending offer.
    pub fn attach_cancel(&self, ft: &mut FinalTransaction, utxos: PendingOfferUtxos) {
        self.attach_pending_inputs(ft, utxos, &LendingOfferWitnessBranch::Cancel);
    }

    /// Spends `utxos` to repay part of the debt and unlock part of the collateral by
    /// `amounts` at `now` with the collateral `price`. Returns the offer after the repayment and
    /// the payment into the vault, which `current_vault` holds when the offer has one.
    ///
    /// # Errors
    /// Returns an error if the payment is not above 0 and below the debt, `now` is before the
    /// interest start time or the accounting overflows.
    pub fn attach_partial_repayment(
        &self,
        ft: &mut FinalTransaction,
        utxos: ActiveOfferUtxos,
        price: PriceWitness,
        now: u64,
        amounts: PartialRepaymentAmounts,
        current_vault: Option<LenderPrincipalVaultStorage>,
    ) -> Result<(Self, VaultPayment), LendingOfferError> {
        let PartialRepaymentAmounts {
            principal_to_repay,
            collateral_to_unlock,
        } = amounts;

        let repayment = self.debt_at(now)?.partial_repayment(principal_to_repay)?;
        let new_storage = self.storage.with_repayment(
            now,
            repayment.repaid_principal,
            collateral_to_unlock,
            repayment.unpaid_interest_after,
        )?;

        let branch = LendingOfferWitnessBranch::PartialRepayment {
            price,
            collateral_to_unlock,
            principal_to_repay,
            current_vault,
        };

        self.attach_active_inputs(ft, utxos, &branch);

        let payment = VaultPayment {
            payment_amount: principal_to_repay,
            interest_paid: repayment.repaid_fees,
            is_finalized_after: false,
        };

        Ok((self.next(new_storage), payment))
    }

    /// Spends `utxos` to repay the whole debt at `now`. Returns the payment into the vault,
    /// which `current_vault` holds when the offer has one.
    ///
    /// # Errors
    /// Returns an error if `now` is before the interest start time or the debt overflows.
    pub fn attach_final_repayment(
        &self,
        ft: &mut FinalTransaction,
        utxos: ActiveOfferUtxos,
        now: u64,
        current_vault: Option<LenderPrincipalVaultStorage>,
    ) -> Result<VaultPayment, LendingOfferError> {
        let payment = self.debt_repayment(now)?;

        self.attach_active_inputs(
            ft,
            utxos,
            &LendingOfferWitnessBranch::FinalRepayment { current_vault },
        );

        Ok(payment)
    }

    /// Spends `utxos` for the lender to take the collateral after the offer term. The vault,
    /// which `current_vault` holds when the offer has one, is spent through its liquidation
    /// withdrawal.
    pub fn attach_lender_liquidation(
        &self,
        ft: &mut FinalTransaction,
        utxos: ActiveOfferUtxos,
        current_vault: Option<LenderPrincipalVaultStorage>,
    ) {
        self.attach_active_inputs(
            ft,
            utxos,
            &LendingOfferWitnessBranch::LenderLiquidation { current_vault },
        );
    }

    /// Spends `utxos` for a third party to repay the whole debt at `now` with the collateral
    /// `price` and take the collateral. Returns the payment into the vault, which `current_vault`
    /// holds when the offer has one.
    ///
    /// # Errors
    /// Returns an error if `now` is before the interest start time or the debt overflows.
    pub fn attach_third_party_liquidation(
        &self,
        ft: &mut FinalTransaction,
        utxos: ActiveOfferUtxos,
        price: PriceWitness,
        now: u64,
        current_vault: Option<LenderPrincipalVaultStorage>,
    ) -> Result<VaultPayment, LendingOfferError> {
        let payment = self.debt_repayment(now)?;

        let branch = LendingOfferWitnessBranch::ThirdPartyLiquidation {
            price,
            current_vault,
        };

        self.attach_active_inputs(ft, utxos, &branch);

        Ok(payment)
    }

    /// The payment of the whole debt at `now`, which finalizes the vault.
    fn debt_repayment(&self, now: u64) -> Result<VaultPayment, LendingOfferError> {
        let debt = self.debt_at(now)?;

        Ok(VaultPayment {
            payment_amount: debt.current_debt,
            interest_paid: debt.interest_due,
            is_finalized_after: true,
        })
    }

    fn attach_input(
        &self,
        ft: &mut FinalTransaction,
        offer_utxo: UTXO,
        branch: &LendingOfferWitnessBranch,
    ) {
        attach_program_input(
            ft,
            &self.program,
            offer_utxo,
            branch.build_witness(&self.storage),
        );
    }

    /// Adds the offer input and, right after it, the counterparty NFT and locked asset inputs that
    /// the offer unlocks.
    fn attach_pending_inputs(
        &self,
        ft: &mut FinalTransaction,
        utxos: PendingOfferUtxos,
        branch: &LendingOfferWitnessBranch,
    ) {
        let offer_input_index = next_input_index(ft);
        let script_auth = self.script_auth();

        self.attach_input(ft, utxos.offer, branch);

        script_auth.attach_unlocking(ft, utxos.counterparty_nft, offer_input_index);
        script_auth.attach_unlocking(ft, utxos.locked_asset, offer_input_index);
    }

    /// Adds the offer input and, right after it, the collateral input that the offer unlocks.
    fn attach_active_inputs(
        &self,
        ft: &mut FinalTransaction,
        utxos: ActiveOfferUtxos,
        branch: &LendingOfferWitnessBranch,
    ) {
        let offer_input_index = next_input_index(ft);

        self.attach_input(ft, utxos.offer, branch);

        self.script_auth()
            .attach_unlocking(ft, utxos.collateral, offer_input_index);
    }

    /// The same offer with `storage`.
    fn next(&self, storage: LendingOfferStorage) -> Self {
        Self {
            program: with_storage(self.program.clone(), &storage),
            storage,
            ..*self
        }
    }
}
