use simplex::TestContext;
use simplex::simplicityhl::elements::Txid;
use simplex::transaction::UTXO;

use lending_contracts_v2::lender_principal_vault::{
    LenderPrincipalVault, LenderPrincipalVaultStorage,
};
use lending_contracts_v2::lending_offer::layout::{FinalRepaymentInput, FinalRepaymentOutput};
use lending_contracts_v2::lending_offer::{
    LendingOfferWitnessBranch, PartialRepaymentAmounts, SECONDS_PER_YEAR,
};

use crate::lending_offer::fixture::{
    ACCEPTANCE_TIME, ActiveFixture, COLLATERAL_AMOUNT, Creator, FinalRepayment, OFFER_DURATION,
    offer_branch, valid_price,
};
use crate::support::{chain, expect, tamper};

const CREATORS: [Creator; 2] = [Creator::Borrower, Creator::Lender];

const DAY: u64 = 24 * 60 * 60;
/// Half a month after the acceptance, when some interest has accrued.
const REPAYMENT_TIME: u64 = ACCEPTANCE_TIME + 15 * DAY;

/// The final repayment at the repayment time.
fn final_repayment(
    context: &TestContext,
    fixture: &ActiveFixture,
) -> anyhow::Result<FinalRepayment> {
    fixture.final_repayment(context, REPAYMENT_TIME)
}

/// An offer of `creator` with a vault that a partial repayment of half the principal, unlocking
/// `collateral_to_unlock`, created 5 days after the acceptance.
fn with_vault(
    context: &TestContext,
    creator: Creator,
    collateral_to_unlock: u64,
) -> anyhow::Result<ActiveFixture> {
    let mut fixture = ActiveFixture::deploy(context, creator)?;
    let time = ACCEPTANCE_TIME + 5 * DAY;

    let repayment = fixture.partial_repayment(
        context,
        valid_price(&fixture.oracle, time),
        time,
        PartialRepaymentAmounts {
            principal_to_repay: 500_000,
            collateral_to_unlock,
        },
    )?;
    fixture.apply(context, repayment)?;

    Ok(fixture)
}

/// Broadcasts the final repayment of `fixture` at `now` and checks what it leaves on the chain:
/// the vault finalized with the debt supplied and the locked collateral back with the borrower.
fn assert_repaid(context: &TestContext, fixture: &ActiveFixture, now: u64) -> anyhow::Result<()> {
    let debt = fixture.offer.debt_at(now)?;
    let locked_collateral = fixture.offer.get_storage().locked_collateral()?;
    let (before, balance_before) = match &fixture.vault {
        Some((vault, utxo)) => (vault.get_storage(), utxo.explicit_amount()),
        None => (
            LenderPrincipalVaultStorage::new(
                fixture.assets.lender_nft,
                fixture.assets.lending_offer,
            ),
            0,
        ),
    };

    let repayment = fixture.final_repayment(context, now)?;
    let txid = chain::broadcast(context, &repayment.tx)?;

    // The vault is finalized with the whole debt supplied
    let vault = vault_utxo(context, txid, &repayment.vault)?;
    assert_eq!(vault.explicit_asset(), fixture.assets.principal);
    assert_eq!(vault.explicit_amount(), balance_before + debt.current_debt);
    assert_eq!(
        repayment.vault.get_storage(),
        LenderPrincipalVaultStorage {
            is_finalized: true,
            supplied_amount: before.supplied_amount + debt.current_debt,
            supplied_fee: before.supplied_fee + debt.interest_due,
            ..before
        }
    );

    // The borrower NFT and the offer are burned, the collateral is back with the borrower
    for asset in [fixture.assets.borrower_nft, fixture.assets.lending_offer] {
        assert!(
            chain::signer_utxo(context, asset).is_err(),
            "the final repayment burns {asset}"
        );
    }
    chain::output_of(context, txid, &chain::signer_script(context), |utxo| {
        utxo.explicit_asset() == fixture.assets.collateral
            && utxo.explicit_amount() == locked_collateral
    })?;

    Ok(())
}

fn vault_utxo(
    context: &TestContext,
    txid: Txid,
    vault: &LenderPrincipalVault,
) -> anyhow::Result<UTXO> {
    chain::output_of(context, txid, &vault.get_script_pubkey(), |_| true)
}

#[simplex::test]
fn unlocks_when_debt_repaid_without_vault(context: TestContext) -> anyhow::Result<()> {
    for creator in CREATORS {
        let fixture = ActiveFixture::deploy(&context, creator)?;
        assert!(fixture.offer.debt_at(REPAYMENT_TIME)?.interest_due > 0);

        assert_repaid(&context, &fixture, REPAYMENT_TIME)?;
    }

    Ok(())
}

/// A partial repayment created the vault and unlocked part of the collateral.
#[simplex::test]
fn unlocks_when_debt_repaid_into_vault(context: TestContext) -> anyhow::Result<()> {
    for creator in CREATORS {
        let fixture = with_vault(&context, creator, 100_000)?;
        assert!(fixture.offer.get_storage().locked_collateral()? < COLLATERAL_AMOUNT);

        assert_repaid(&context, &fixture, REPAYMENT_TIME)?;
    }

    Ok(())
}

/// Nothing stops the repayment once the term is over, while the lender has not liquidated.
#[simplex::test]
fn unlocks_when_debt_repaid_after_term(context: TestContext) -> anyhow::Result<()> {
    let fixture = ActiveFixture::deploy(&context, Creator::Borrower)?;

    assert_repaid(
        &context,
        &fixture,
        ACCEPTANCE_TIME + OFFER_DURATION + SECONDS_PER_YEAR,
    )
}

// Borrower NFT

/// Another NFT than the borrower's is burned in its place.
#[simplex::test]
fn rejects_without_borrower_nft(context: TestContext) -> anyhow::Result<()> {
    let fixture = ActiveFixture::deploy(&context, Creator::Borrower)?;
    let other_nft = fixture.assets.harvester;

    let mut repayment = final_repayment(&context, &fixture)?;

    tamper::input_utxo(
        &mut repayment.tx,
        FinalRepayment::input(FinalRepaymentInput::BorrowerNft),
        chain::signer_utxo(&context, other_nft)?,
    );
    tamper::output(
        &mut repayment.tx,
        FinalRepayment::output(FinalRepaymentOutput::BorrowerNft),
        |output| output.asset = other_nft,
    );

    expect::rejects(&context, &repayment.tx, FinalRepayment::OFFER_INPUT);

    Ok(())
}

// Burns

#[simplex::test]
fn rejects_borrower_nft_not_burned(context: TestContext) -> anyhow::Result<()> {
    rejects_output_kept(&context, FinalRepaymentOutput::BorrowerNft)
}

#[simplex::test]
fn rejects_offer_not_burned(context: TestContext) -> anyhow::Result<()> {
    rejects_output_kept(&context, FinalRepaymentOutput::Offer)
}

#[simplex::test]
fn rejects_tick_not_burned(context: TestContext) -> anyhow::Result<()> {
    rejects_output_kept(&context, FinalRepaymentOutput::Tick)
}

/// `output` goes to the signer instead of being burned.
fn rejects_output_kept(context: &TestContext, output: FinalRepaymentOutput) -> anyhow::Result<()> {
    let fixture = ActiveFixture::deploy(context, Creator::Borrower)?;
    let mut repayment = final_repayment(context, &fixture)?;

    tamper::output(
        &mut repayment.tx,
        FinalRepayment::output(output),
        |output| {
            output.script_pubkey = chain::signer_script(context);
        },
    );

    expect::rejects(context, &repayment.tx, FinalRepayment::OFFER_INPUT);

    Ok(())
}

// Debt

/// The repayment pays the debt of an earlier time than the Tick tells, short of the interest
/// accrued since.
#[simplex::test]
fn rejects_debt_of_earlier_time(context: TestContext) -> anyhow::Result<()> {
    let fixture = ActiveFixture::deploy(&context, Creator::Borrower)?;
    let later = REPAYMENT_TIME + DAY;
    assert!(fixture.offer.debt_at(later)? != fixture.offer.debt_at(REPAYMENT_TIME)?);

    let mut repayment = final_repayment(&context, &fixture)?;

    tamper::input_utxo(
        &mut repayment.tx,
        FinalRepayment::input(FinalRepaymentInput::Tick),
        fixture.oracle.tick(&context, later)?,
    );
    tamper::output(
        &mut repayment.tx,
        FinalRepayment::output(FinalRepaymentOutput::Tick),
        |output| output.amount = later,
    );

    expect::rejects(&context, &repayment.tx, FinalRepayment::OFFER_INPUT);

    Ok(())
}

#[simplex::test]
fn rejects_short_vault_payment(context: TestContext) -> anyhow::Result<()> {
    for fixture in [
        ActiveFixture::deploy(&context, Creator::Borrower)?,
        with_vault(&context, Creator::Borrower, 0)?,
    ] {
        let mut repayment = final_repayment(&context, &fixture)?;

        tamper::shorten_output(
            &mut repayment.tx,
            FinalRepayment::output(FinalRepaymentOutput::Vault),
            chain::signer_script(&context),
        );

        expect::rejects(&context, &repayment.tx, FinalRepayment::OFFER_INPUT);
    }

    Ok(())
}

/// The vault takes the whole debt but stays open to supplies.
#[simplex::test]
fn rejects_vault_not_finalized(context: TestContext) -> anyhow::Result<()> {
    let fixture = ActiveFixture::deploy(&context, Creator::Borrower)?;
    let mut repayment = final_repayment(&context, &fixture)?;

    let unfinalized = LenderPrincipalVault::new(
        repayment.vault.get_parameters(),
        LenderPrincipalVaultStorage {
            is_finalized: false,
            ..repayment.vault.get_storage()
        },
        *repayment.vault.get_network(),
    );

    tamper::output(
        &mut repayment.tx,
        FinalRepayment::output(FinalRepaymentOutput::Vault),
        |output| output.script_pubkey = unfinalized.get_script_pubkey(),
    );

    expect::rejects(&context, &repayment.tx, FinalRepayment::OFFER_INPUT);

    Ok(())
}

/// The offer has a vault, and the witness claims it has none to pay the debt into a new one.
#[simplex::test]
fn rejects_second_vault(context: TestContext) -> anyhow::Result<()> {
    let fixture = with_vault(&context, Creator::Borrower, 0)?;
    let mut repayment = final_repayment(&context, &fixture)?;

    offer_branch(
        &mut repayment.tx,
        FinalRepayment::OFFER_INPUT,
        &fixture.offer,
        LendingOfferWitnessBranch::FinalRepayment {
            current_vault: None,
        },
    );

    expect::rejects(&context, &repayment.tx, FinalRepayment::OFFER_INPUT);

    Ok(())
}
