use simplex::TestContext;

use lending_contracts_v2::lender_principal_vault::{
    LenderPrincipalVault, LenderPrincipalVaultStorage,
};
use lending_contracts_v2::lending_offer::layout::{PartialRepaymentInput, PartialRepaymentOutput};
use lending_contracts_v2::lending_offer::{
    CollateralPrice, LendingOfferWitnessBranch, PartialRepaymentAmounts, is_healthy,
};
use lending_contracts_v2::utils::rate::RATE_SCALE;

use crate::lending_offer::fixture::{
    ACCEPTANCE_TIME, ActiveFixture, COLLATERAL_AMOUNT, Creator, DECIMALS, PRICE, Repayment,
    offer_branch, valid_price,
};
use crate::support::{chain, expect, tamper};

const CREATORS: [Creator; 2] = [Creator::Borrower, Creator::Lender];

const DAY: u64 = 24 * 60 * 60;
/// Half a month after the acceptance, when some interest has accrued.
const REPAYMENT_TIME: u64 = ACCEPTANCE_TIME + 15 * DAY;
/// Half the principal, well above the interest due.
const REPAYMENT: u64 = 500_000;

fn amounts(principal_to_repay: u64, collateral_to_unlock: u64) -> PartialRepaymentAmounts {
    PartialRepaymentAmounts {
        principal_to_repay,
        collateral_to_unlock,
    }
}

/// A repayment of `REPAYMENT` at the repayment time with a valid price that unlocks nothing.
fn repayment(context: &TestContext, fixture: &ActiveFixture) -> anyhow::Result<Repayment> {
    fixture.partial_repayment(
        context,
        valid_price(&fixture.oracle, REPAYMENT_TIME),
        REPAYMENT_TIME,
        amounts(REPAYMENT, 0),
    )
}

/// The vault of the fixture, which a repayment created.
fn vault(fixture: &ActiveFixture) -> (LenderPrincipalVaultStorage, u64) {
    let (vault, utxo) = fixture
        .vault
        .as_ref()
        .expect("a repayment created the vault");

    (vault.get_storage(), utxo.explicit_amount())
}

#[simplex::test]
fn unlocks_when_first_repayment_creates_vault(context: TestContext) -> anyhow::Result<()> {
    for creator in CREATORS {
        let mut fixture = ActiveFixture::deploy(&context, creator)?;
        let interest_due = fixture.offer.debt_at(REPAYMENT_TIME)?.interest_due;
        assert!(interest_due > 0);

        fixture.apply(&context, repayment(&context, &fixture)?)?;

        // The interest is repaid first
        let state = fixture.offer.get_storage().state;
        assert!(state.has_vault);
        assert_eq!(state.last_repayment_time, REPAYMENT_TIME);
        assert_eq!(state.already_repaid_principal, REPAYMENT - interest_due);
        assert_eq!(state.unpaid_interest, 0);
        assert_eq!(state.unlocked_collateral_amount, 0);

        // The vault holds the payment alone
        let (storage, balance) = vault(&fixture);
        assert_eq!(balance, REPAYMENT);
        assert_eq!(
            storage,
            LenderPrincipalVaultStorage {
                supplied_amount: REPAYMENT,
                supplied_fee: interest_due,
                ..LenderPrincipalVaultStorage::new(
                    fixture.assets.lender_nft,
                    fixture.assets.lending_offer
                )
            }
        );

        assert_eq!(
            fixture.utxos.collateral.explicit_amount(),
            COLLATERAL_AMOUNT
        );
    }

    Ok(())
}

#[simplex::test]
fn unlocks_when_repayment_tops_up_vault(context: TestContext) -> anyhow::Result<()> {
    let mut fixture = ActiveFixture::deploy(&context, Creator::Borrower)?;
    fixture.apply(&context, repayment(&context, &fixture)?)?;

    let (before, balance_before) = vault(&fixture);
    let later = REPAYMENT_TIME + 10 * DAY;
    let top_up = 100_000;
    let interest_due = fixture.offer.debt_at(later)?.interest_due;
    assert!(interest_due > 0);

    let repayment = fixture.partial_repayment(
        &context,
        valid_price(&fixture.oracle, later),
        later,
        amounts(top_up, 0),
    )?;
    fixture.apply(&context, repayment)?;

    let (after, balance_after) = vault(&fixture);
    assert_eq!(balance_after, balance_before + top_up);
    assert_eq!(after.supplied_amount, before.supplied_amount + top_up);
    assert_eq!(after.supplied_fee, before.supplied_fee + interest_due);
    assert!(!after.is_finalized);

    Ok(())
}

/// A payment below the interest due repays no principal, and the rest of the interest is due
/// with the next payment.
#[simplex::test]
fn unlocks_when_repayment_covers_part_of_interest(context: TestContext) -> anyhow::Result<()> {
    let mut fixture = ActiveFixture::deploy(&context, Creator::Borrower)?;
    let interest_due = fixture.offer.debt_at(REPAYMENT_TIME)?.interest_due;
    let payment = interest_due / 2;

    let repayment = fixture.partial_repayment(
        &context,
        valid_price(&fixture.oracle, REPAYMENT_TIME),
        REPAYMENT_TIME,
        amounts(payment, 0),
    )?;
    fixture.apply(&context, repayment)?;

    let state = fixture.offer.get_storage().state;
    assert_eq!(state.already_repaid_principal, 0);
    assert_eq!(state.unpaid_interest, interest_due - payment);
    assert_eq!(vault(&fixture).0.supplied_fee, payment);

    // The next payment covers the unpaid interest and the interest accrued since
    let later = REPAYMENT_TIME + 10 * DAY;
    let next_interest_due = fixture.offer.debt_at(later)?.interest_due;
    assert!(next_interest_due > interest_due - payment);

    let repayment = fixture.partial_repayment(
        &context,
        valid_price(&fixture.oracle, later),
        later,
        amounts(REPAYMENT, 0),
    )?;
    fixture.apply(&context, repayment)?;

    let state = fixture.offer.get_storage().state;
    assert_eq!(
        state.already_repaid_principal,
        REPAYMENT - next_interest_due
    );
    assert_eq!(state.unpaid_interest, 0);
    assert_eq!(vault(&fixture).0.supplied_fee, payment + next_interest_due);

    Ok(())
}

/// The collateral can be unlocked while the offer stays healthy after the repayment.
#[simplex::test]
fn unlocks_collateral_up_to_health_limit(context: TestContext) -> anyhow::Result<()> {
    let mut fixture = ActiveFixture::deploy(&context, Creator::Borrower)?;
    let storage = fixture.offer.get_storage();
    let ltv = storage.terms.liquidation_loan_to_value;
    let price = CollateralPrice::with_decimals(PRICE, DECIMALS)?;
    let remaining_debt = fixture.offer.debt_at(REPAYMENT_TIME)?.current_debt - REPAYMENT;

    // The least collateral that keeps the offer healthy:
    // remaining_debt * RATE_SCALE * scale < ltv * locked * price
    let least_locked = u64::try_from(
        u128::from(remaining_debt) * u128::from(RATE_SCALE) * u128::from(price.scale)
            / (u128::from(ltv) * u128::from(price.price))
            + 1,
    )?;
    assert!(is_healthy(ltv, remaining_debt, least_locked, price));
    assert!(!is_healthy(ltv, remaining_debt, least_locked - 1, price));

    let most_unlocked = COLLATERAL_AMOUNT - least_locked;
    let price_witness = valid_price(&fixture.oracle, REPAYMENT_TIME);

    let unhealthy = fixture.partial_repayment(
        &context,
        price_witness,
        REPAYMENT_TIME,
        amounts(REPAYMENT, most_unlocked + 1),
    )?;
    expect::rejects(&context, &unhealthy.tx, Repayment::OFFER_INPUT);

    let healthy = fixture.partial_repayment(
        &context,
        price_witness,
        REPAYMENT_TIME,
        amounts(REPAYMENT, most_unlocked),
    )?;
    fixture.apply(&context, healthy)?;

    assert_eq!(fixture.utxos.collateral.explicit_amount(), least_locked);
    assert_eq!(
        fixture.offer.get_storage().state.unlocked_collateral_amount,
        most_unlocked
    );

    Ok(())
}

// Borrower NFT

/// Another NFT than the borrower's is spent in its place.
#[simplex::test]
fn rejects_without_borrower_nft(context: TestContext) -> anyhow::Result<()> {
    let fixture = ActiveFixture::deploy(&context, Creator::Borrower)?;
    let other_nft = fixture.assets.harvester;

    let mut repayment = repayment(&context, &fixture)?;

    tamper::input_utxo(
        &mut repayment.tx,
        Repayment::input(PartialRepaymentInput::BorrowerNft),
        chain::signer_utxo(&context, other_nft)?,
    );
    tamper::output(
        &mut repayment.tx,
        Repayment::output(PartialRepaymentOutput::BorrowerNft),
        |output| output.asset = other_nft,
    );

    expect::rejects(&context, &repayment.tx, Repayment::OFFER_INPUT);

    Ok(())
}

#[simplex::test]
fn rejects_borrower_nft_burned(context: TestContext) -> anyhow::Result<()> {
    let fixture = ActiveFixture::deploy(&context, Creator::Borrower)?;
    let mut repayment = repayment(&context, &fixture)?;

    tamper::output(
        &mut repayment.tx,
        Repayment::output(PartialRepaymentOutput::BorrowerNft),
        |output| output.script_pubkey = chain::burn_script(),
    );

    expect::rejects(&context, &repayment.tx, Repayment::OFFER_INPUT);

    Ok(())
}

// Amounts

#[simplex::test]
fn rejects_zero_repayment(context: TestContext) -> anyhow::Result<()> {
    rejects_amounts(&context, |_| amounts(0, 0))
}

/// The whole debt is repaid only through the final repayment, which closes the offer.
#[simplex::test]
fn rejects_repayment_of_whole_debt(context: TestContext) -> anyhow::Result<()> {
    rejects_amounts(&context, |current_debt| amounts(current_debt, 0))
}

#[simplex::test]
fn rejects_unlock_of_all_collateral(context: TestContext) -> anyhow::Result<()> {
    rejects_amounts(&context, |_| amounts(REPAYMENT, COLLATERAL_AMOUNT))
}

/// A valid repayment whose witness names the amounts `amounts` picks from the current debt.
fn rejects_amounts(
    context: &TestContext,
    amounts: impl FnOnce(u64) -> PartialRepaymentAmounts,
) -> anyhow::Result<()> {
    let fixture = ActiveFixture::deploy(context, Creator::Borrower)?;
    let amounts = amounts(fixture.offer.debt_at(REPAYMENT_TIME)?.current_debt);

    let mut repayment = repayment(context, &fixture)?;

    offer_branch(
        &mut repayment.tx,
        Repayment::OFFER_INPUT,
        &fixture.offer,
        LendingOfferWitnessBranch::PartialRepayment {
            price: valid_price(&fixture.oracle, REPAYMENT_TIME),
            collateral_to_unlock: amounts.collateral_to_unlock,
            principal_to_repay: amounts.principal_to_repay,
            current_vault: None,
        },
    );

    expect::rejects(context, &repayment.tx, Repayment::OFFER_INPUT);

    Ok(())
}

// Price, Tick and Verifier

#[simplex::test]
fn rejects_expired_price(context: TestContext) -> anyhow::Result<()> {
    let fixture = ActiveFixture::deploy(&context, Creator::Borrower)?;

    let repayment = fixture.partial_repayment(
        &context,
        fixture.oracle.price(PRICE, DECIMALS, REPAYMENT_TIME),
        REPAYMENT_TIME,
        amounts(REPAYMENT, 0),
    )?;

    expect::rejects(&context, &repayment.tx, Repayment::OFFER_INPUT);

    Ok(())
}

#[simplex::test]
fn rejects_tick_not_burned(context: TestContext) -> anyhow::Result<()> {
    rejects_output_kept(&context, PartialRepaymentOutput::Tick)
}

#[simplex::test]
fn rejects_verifier_not_burned(context: TestContext) -> anyhow::Result<()> {
    rejects_output_kept(&context, PartialRepaymentOutput::Verifier)
}

/// `output` goes to the signer instead of being burned.
fn rejects_output_kept(
    context: &TestContext,
    output: PartialRepaymentOutput,
) -> anyhow::Result<()> {
    let fixture = ActiveFixture::deploy(context, Creator::Borrower)?;
    let mut repayment = repayment(context, &fixture)?;

    tamper::output(&mut repayment.tx, Repayment::output(output), |output| {
        output.script_pubkey = chain::signer_script(context);
    });

    expect::rejects(context, &repayment.tx, Repayment::OFFER_INPUT);

    Ok(())
}

// Offer and collateral

/// The offer stays at its script instead of moving to the state after the repayment.
#[simplex::test]
fn rejects_offer_in_old_state(context: TestContext) -> anyhow::Result<()> {
    let fixture = ActiveFixture::deploy(&context, Creator::Borrower)?;
    let mut repayment = repayment(&context, &fixture)?;

    tamper::output(
        &mut repayment.tx,
        Repayment::output(PartialRepaymentOutput::Offer),
        |output| output.script_pubkey = fixture.offer.get_script_pubkey(),
    );

    expect::rejects(&context, &repayment.tx, Repayment::OFFER_INPUT);

    Ok(())
}

#[simplex::test]
fn rejects_short_collateral(context: TestContext) -> anyhow::Result<()> {
    let fixture = ActiveFixture::deploy(&context, Creator::Borrower)?;
    let mut repayment = repayment(&context, &fixture)?;

    tamper::shorten_output(
        &mut repayment.tx,
        Repayment::output(PartialRepaymentOutput::Collateral),
        chain::signer_script(&context),
    );

    expect::rejects(&context, &repayment.tx, Repayment::OFFER_INPUT);

    Ok(())
}

// Vault

#[simplex::test]
fn rejects_short_vault_payment(context: TestContext) -> anyhow::Result<()> {
    let fixture = ActiveFixture::deploy(&context, Creator::Borrower)?;
    let mut repayment = repayment(&context, &fixture)?;

    tamper::shorten_output(
        &mut repayment.tx,
        Repayment::output(PartialRepaymentOutput::Vault),
        chain::signer_script(&context),
    );

    expect::rejects(&context, &repayment.tx, Repayment::OFFER_INPUT);

    Ok(())
}

/// The new vault books more fee than the repayment paid.
#[simplex::test]
fn rejects_vault_with_other_fee(context: TestContext) -> anyhow::Result<()> {
    let fixture = ActiveFixture::deploy(&context, Creator::Borrower)?;
    let mut repayment = repayment(&context, &fixture)?;

    let storage = repayment.vault.get_storage();
    let other_vault = LenderPrincipalVault::new(
        repayment.vault.get_parameters(),
        LenderPrincipalVaultStorage {
            supplied_fee: storage.supplied_fee + 1,
            ..storage
        },
        *repayment.vault.get_network(),
    );

    tamper::output(
        &mut repayment.tx,
        Repayment::output(PartialRepaymentOutput::Vault),
        |output| output.script_pubkey = other_vault.get_script_pubkey(),
    );

    expect::rejects(&context, &repayment.tx, Repayment::OFFER_INPUT);

    Ok(())
}

/// The offer has a vault, and the witness claims it has none to create another.
#[simplex::test]
fn rejects_second_vault(context: TestContext) -> anyhow::Result<()> {
    let mut fixture = ActiveFixture::deploy(&context, Creator::Borrower)?;
    fixture.apply(&context, repayment(&context, &fixture)?)?;

    let later = REPAYMENT_TIME + 10 * DAY;
    let price = valid_price(&fixture.oracle, later);
    let mut repayment = fixture.partial_repayment(&context, price, later, amounts(REPAYMENT, 0))?;

    offer_branch(
        &mut repayment.tx,
        Repayment::OFFER_INPUT,
        &fixture.offer,
        LendingOfferWitnessBranch::PartialRepayment {
            price,
            collateral_to_unlock: 0,
            principal_to_repay: REPAYMENT,
            current_vault: None,
        },
    );

    expect::rejects(&context, &repayment.tx, Repayment::OFFER_INPUT);

    Ok(())
}
