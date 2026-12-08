use simplex::TestContext;
use simplex::transaction::{FinalTransaction, NativeSignature, PartialInput, PartialOutput, UTXO};

use lending_contracts_v2::lender_principal_vault::LenderPrincipalVault;
use lending_contracts_v2::lending_offer::OfferType;
use lending_contracts_v2::lending_offer::PartialRepaymentAmounts;
use lending_contracts_v2::utils::auth_transfer::AuthTransfer;

use crate::lending_offer::fixture::{
    ACCEPTANCE_TIME, Accept, ActiveFixture, Assets, Cancel, DAY, DECIMALS, FinalRepayment,
    LenderLiquidation, OFFER_DURATION, PRICE_VALIDITY, PendingFixture, Repayment,
    ThirdPartyLiquidation, valid_price,
};
use crate::support::{chain, cost};

/// One unit of the collateral is worth 0.25 of the principal, low enough to liquidate an offer
/// with half its principal repaid.
const LOW_PRICE: u64 = 250;

/// The auth UTXO of a vault withdrawal, the first input and output.
const FIRST_AUTH: AuthTransfer = AuthTransfer {
    input_index: 0,
    output_index: 0,
};

/// Prints the cost of the offer input of `tx` under `label`, and checks the input pays for it.
fn report(
    context: &TestContext,
    label: &str,
    tx: &FinalTransaction,
    offer_input: usize,
) -> anyhow::Result<()> {
    let cost = cost::of_input(context, tx, offer_input)?;
    eprintln!("{label}: {cost}");

    anyhow::ensure!(
        cost.cost_wu <= cost.budget_wu,
        "{label}: the witness does not pay for the program"
    );

    Ok(())
}

/// Creates an offer of `offer_type` and accepts it at the acceptance time, reporting the accept.
fn accepted(context: &TestContext, offer_type: OfferType) -> anyhow::Result<ActiveFixture> {
    let pending = PendingFixture::deploy(context, offer_type)?;
    let accept = pending.accept(
        context,
        valid_price(&pending.oracle, ACCEPTANCE_TIME),
        ACCEPTANCE_TIME,
    )?;

    report(
        context,
        &format!("{offer_type:?} offer: accept"),
        &accept.tx,
        Accept::OFFER_INPUT,
    )?;

    ActiveFixture::accepted(context, pending, accept)
}

/// Repays `principal_to_repay` `days` after the acceptance, unlocking `collateral_to_unlock`, and
/// reports it.
fn repay_part(
    context: &TestContext,
    fixture: &mut ActiveFixture,
    days: u64,
    principal_to_repay: u64,
    collateral_to_unlock: u64,
) -> anyhow::Result<()> {
    let now = ACCEPTANCE_TIME + days * DAY;
    let label = match fixture.vault {
        None => "partial repayment, new vault",
        Some(_) => "partial repayment, vault top-up",
    };

    let repayment = fixture.partial_repayment(
        context,
        valid_price(&fixture.oracle, now),
        now,
        PartialRepaymentAmounts {
            principal_to_repay,
            collateral_to_unlock,
        },
    )?;
    report(context, label, &repayment.tx, Repayment::OFFER_INPUT)?;

    fixture.apply(context, repayment)
}

/// The finalized vault an offer leaves, as the chain holds it.
struct Vault {
    vault: LenderPrincipalVault,
    utxo: UTXO,
}

impl Vault {
    fn created(
        context: &TestContext,
        tx: &FinalTransaction,
        vault: LenderPrincipalVault,
    ) -> anyhow::Result<Self> {
        let txid = chain::broadcast(context, tx)?;
        let utxo = chain::output_of(context, txid, &vault.get_script_pubkey(), |_| true)?;

        anyhow::ensure!(
            vault.get_storage().is_finalized,
            "the offer finalizes the vault"
        );
        anyhow::ensure!(
            utxo.explicit_amount()
                == vault.available_lender_shares()? + vault.available_protocol_fee()?,
            "the vault holds exactly what its accounting says"
        );

        Ok(Self { vault, utxo })
    }

    /// The lender takes its whole share, burning the lender NFT, and the vault stays with the
    /// protocol fee.
    fn lender_withdraws(self, context: &TestContext, assets: &Assets) -> anyhow::Result<Self> {
        let shares = self.vault.available_lender_shares()?;

        let mut tx = FinalTransaction::new();
        spend_signer_utxo(&mut tx, &chain::signer_utxo(context, assets.lender_nft)?);
        tx.add_output(PartialOutput::new(
            chain::burn_script(),
            1,
            assets.lender_nft,
        ));

        let next = self
            .vault
            .attach_full_withdrawal(&mut tx, self.utxo, FIRST_AUTH)?
            .ok_or_else(|| anyhow::anyhow!("the protocol fee stays in the vault"))?;
        tx.add_output(PartialOutput::new(
            chain::signer_script(context),
            shares,
            assets.principal,
        ));

        let txid = chain::broadcast(context, &tx)?;
        let utxo = chain::output_of(context, txid, &next.get_script_pubkey(), |_| true)?;

        Ok(Self { vault: next, utxo })
    }

    /// The protocol harvester takes the fee, keeping its NFT, which closes the vault.
    fn harvester_closes(self, context: &TestContext, assets: &Assets) -> anyhow::Result<()> {
        let fee = self.vault.available_protocol_fee()?;
        anyhow::ensure!(
            fee == self.utxo.explicit_amount(),
            "only the protocol fee is left in the vault"
        );

        let signer_script = chain::signer_script(context);
        let vault_script = self.vault.get_script_pubkey();

        let mut tx = FinalTransaction::new();
        spend_signer_utxo(&mut tx, &chain::signer_utxo(context, assets.harvester)?);
        tx.add_output(PartialOutput::new(
            signer_script.clone(),
            1,
            assets.harvester,
        ));

        let next = self
            .vault
            .attach_harvester_withdrawal(&mut tx, self.utxo, FIRST_AUTH)?;
        anyhow::ensure!(next.is_none(), "the fee is all the vault holds");
        tx.add_output(PartialOutput::new(signer_script, fee, assets.principal));

        chain::broadcast(context, &tx)?;

        anyhow::ensure!(
            context
                .get_default_provider()
                .fetch_scripthash_utxos(&vault_script)?
                .is_empty(),
            "the vault is closed"
        );

        Ok(())
    }
}

fn spend_signer_utxo(tx: &mut FinalTransaction, utxo: &UTXO) {
    tx.add_input(
        PartialInput::new(utxo.clone()),
        Some(NativeSignature::Ecdsa),
    );
}

/// The borrower repays in parts, unlocking collateral on the way, and then the rest. The lender
/// and the protocol harvester empty the vault.
#[simplex::test]
fn repaid_in_parts(context: TestContext) -> anyhow::Result<()> {
    for offer_type in OfferType::ALL {
        let mut fixture = accepted(&context, offer_type)?;

        repay_part(&context, &mut fixture, 10, 300_000, 200_000)?;
        repay_part(&context, &mut fixture, 20, 300_000, 0)?;

        let repayment = fixture.final_repayment(&context, ACCEPTANCE_TIME + 29 * DAY)?;
        report(
            &context,
            "final repayment, vault",
            &repayment.tx,
            FinalRepayment::OFFER_INPUT,
        )?;

        Vault::created(&context, &repayment.tx, repayment.vault)?
            .lender_withdraws(&context, &fixture.assets)?
            .harvester_closes(&context, &fixture.assets)?;
    }

    Ok(())
}

/// The borrower repays the whole debt at once, which creates the vault finalized.
#[simplex::test]
fn repaid_at_once(context: TestContext) -> anyhow::Result<()> {
    let fixture = accepted(&context, OfferType::Borrower)?;

    let repayment = fixture.final_repayment(&context, ACCEPTANCE_TIME + 29 * DAY)?;
    report(
        &context,
        "final repayment, new vault",
        &repayment.tx,
        FinalRepayment::OFFER_INPUT,
    )?;

    Vault::created(&context, &repayment.tx, repayment.vault)?
        .lender_withdraws(&context, &fixture.assets)?
        .harvester_closes(&context, &fixture.assets)
}

/// The borrower repays part, the price falls, and a third party liquidates the offer.
#[simplex::test]
fn liquidated_by_third_party(context: TestContext) -> anyhow::Result<()> {
    for (offer_type, repays_first) in [
        (OfferType::Borrower, true),
        (OfferType::Lender, true),
        (OfferType::Borrower, false),
    ] {
        let mut fixture = accepted(&context, offer_type)?;

        if repays_first {
            repay_part(&context, &mut fixture, 10, 500_000, 0)?;
        }

        let now = ACCEPTANCE_TIME + 20 * DAY;
        let price = fixture
            .oracle
            .price(LOW_PRICE, DECIMALS, now + PRICE_VALIDITY);
        let liquidation = fixture.third_party_liquidation(&context, price, now)?;
        let label = match repays_first {
            true => "third-party liquidation, vault",
            false => "third-party liquidation, new vault",
        };
        report(
            &context,
            label,
            &liquidation.tx,
            ThirdPartyLiquidation::OFFER_INPUT,
        )?;

        Vault::created(&context, &liquidation.tx, liquidation.vault)?
            .lender_withdraws(&context, &fixture.assets)?
            .harvester_closes(&context, &fixture.assets)?;
    }

    Ok(())
}

/// The borrower repays part and nothing more, and the lender takes the collateral and its share
/// of the vault after the term. The protocol harvester closes the vault.
#[simplex::test]
fn liquidated_by_lender(context: TestContext) -> anyhow::Result<()> {
    for offer_type in OfferType::ALL {
        let mut fixture = accepted(&context, offer_type)?;

        repay_part(&context, &mut fixture, 10, 500_000, 0)?;

        let liquidation =
            fixture.lender_liquidation(&context, ACCEPTANCE_TIME + OFFER_DURATION + DAY)?;
        report(
            &context,
            "lender liquidation, vault",
            &liquidation.tx,
            LenderLiquidation::OFFER_INPUT,
        )?;

        let vault = liquidation
            .vault
            .ok_or_else(|| anyhow::anyhow!("the protocol fee stays in the vault"))?;
        Vault::created(&context, &liquidation.tx, vault)?
            .harvester_closes(&context, &fixture.assets)?;
    }

    Ok(())
}

/// The creator cancels the offer nobody accepted.
#[simplex::test]
fn cancelled(context: TestContext) -> anyhow::Result<()> {
    for offer_type in OfferType::ALL {
        let fixture = PendingFixture::deploy(&context, offer_type)?;
        let cancel = fixture.cancel(&context)?;

        report(
            &context,
            &format!("{offer_type:?} offer: cancel"),
            &cancel.tx,
            Cancel::OFFER_INPUT,
        )?;

        chain::broadcast(&context, &cancel.tx)?;
    }

    Ok(())
}
