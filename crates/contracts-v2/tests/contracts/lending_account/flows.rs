use simplex::TestContext;
use simplex::transaction::FinalTransaction;

use lending_contracts_v2::lending_offer::OfferType;

use crate::lending_account::fixture::{Creation, Fixture};
use crate::lending_offer::fixture::{
    ACCEPTANCE_TIME, Accept, ActiveFixture, DAY, PendingFixture, valid_price,
};
use crate::support::{chain, cost};

/// Prints the cost of the program `tx` runs at `input` under `label`, and checks the input pays
/// for it.
fn report(
    context: &TestContext,
    label: &str,
    tx: &FinalTransaction,
    input: usize,
) -> anyhow::Result<()> {
    let cost = cost::of_input(context, tx, input)?;
    eprintln!("{label}: {cost}");

    anyhow::ensure!(
        cost.cost_wu <= cost.budget_wu,
        "{label}: the witness does not pay for the program"
    );

    Ok(())
}

/// A new account creates an offer of `offer_type`, reporting the creation.
fn created(context: &TestContext, offer_type: OfferType) -> anyhow::Result<PendingFixture> {
    let mut fixture = Fixture::deploy(context)?;
    let creation = fixture.creation(context, offer_type)?;

    report(
        context,
        &format!("{offer_type:?} offer: creation"),
        &creation.tx,
        Creation::ACCOUNT_INPUT,
    )?;

    let txid = fixture.create(context, &creation)?;

    fixture.into_pending(context, creation, txid)
}

/// The counterparty accepts the offer the account created at the acceptance time.
fn accepted(context: &TestContext, offer_type: OfferType) -> anyhow::Result<ActiveFixture> {
    let pending = created(context, offer_type)?;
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

#[simplex::test]
fn created_offer_is_accepted(context: TestContext) -> anyhow::Result<()> {
    for offer_type in OfferType::ALL {
        accepted(&context, offer_type)?;
    }

    Ok(())
}

#[simplex::test]
fn created_offer_is_cancelled(context: TestContext) -> anyhow::Result<()> {
    for offer_type in OfferType::ALL {
        let pending = created(&context, offer_type)?;

        chain::broadcast(&context, &pending.cancel(&context)?.tx)?;
    }

    Ok(())
}

#[simplex::test]
fn created_offer_is_repaid(context: TestContext) -> anyhow::Result<()> {
    for offer_type in OfferType::ALL {
        let active = accepted(&context, offer_type)?;
        let repayment = active.final_repayment(&context, ACCEPTANCE_TIME + 10 * DAY)?;

        chain::broadcast(&context, &repayment.tx)?;
    }

    Ok(())
}
