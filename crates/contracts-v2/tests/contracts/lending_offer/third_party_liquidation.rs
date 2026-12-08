use simplex::TestContext;

use lending_contracts_v2::lender_principal_vault::{
    LenderPrincipalVault, LenderPrincipalVaultStorage,
};
use lending_contracts_v2::lending_offer::OfferType;
use lending_contracts_v2::lending_offer::layout::{
    ThirdPartyLiquidationInput, ThirdPartyLiquidationOutput,
};
use lending_contracts_v2::lending_offer::{
    CollateralPrice, LendingOfferWitnessBranch, PriceWitness,
};

use crate::lending_offer::fixture::{
    ACCEPTANCE_TIME, ActiveFixture, COLLATERAL_AMOUNT, DAY, DECIMALS, PRICE, PRICE_VALIDITY, Rates,
    ThirdPartyLiquidation, offer_branch,
};
use crate::support::oracle::Oracle;
use crate::support::{chain, expect, tamper};

/// Half a month after the acceptance, within the term.
const LIQUIDATION_TIME: u64 = ACCEPTANCE_TIME + 15 * DAY;
/// One unit of the collateral is worth 0.25 of the principal: the debt, at least half the
/// principal even after the partial repayment of `deploy_with_vault`, is above 80% of the 500_000
/// value of the collateral.
const LOW_PRICE: u64 = 250;

/// The low price, valid at `now`.
fn low_price(oracle: &Oracle, now: u64) -> PriceWitness {
    oracle.price(LOW_PRICE, DECIMALS, now + PRICE_VALIDITY)
}

fn liquidation(
    context: &TestContext,
    fixture: &ActiveFixture,
) -> anyhow::Result<ThirdPartyLiquidation> {
    fixture.third_party_liquidation(
        context,
        low_price(&fixture.oracle, LIQUIDATION_TIME),
        LIQUIDATION_TIME,
    )
}

/// Broadcasts the liquidation of `fixture` at `now` with `price` and checks what it leaves on the
/// chain: the vault finalized with the debt supplied, the liquidation fee under the AssetAuth of
/// the protocol harvester, and the rest of the collateral with the liquidator.
fn assert_liquidated(
    context: &TestContext,
    fixture: &ActiveFixture,
    price: PriceWitness,
    now: u64,
) -> anyhow::Result<()> {
    let debt = fixture.offer.debt_at(now)?;
    let locked_collateral = fixture.offer.get_storage().locked_collateral()?;
    let fee = fixture.offer.liquidation_collateral_fee()?;
    assert!(fee > 0);
    assert!(fixture.offer.is_liquidatable(
        now,
        CollateralPrice::from_feed(price.signed_price.get_price())?
    )?);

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

    let liquidation = fixture.third_party_liquidation(context, price, now)?;
    let txid = chain::broadcast(context, &liquidation.tx)?;

    // The vault is finalized with the whole debt supplied
    let vault = chain::output_of(
        context,
        txid,
        &liquidation.vault.get_script_pubkey(),
        |_| true,
    )?;
    assert_eq!(vault.explicit_amount(), balance_before + debt.current_debt);
    assert_eq!(
        liquidation.vault.get_storage(),
        LenderPrincipalVaultStorage {
            is_finalized: true,
            supplied_amount: before.supplied_amount + debt.current_debt,
            supplied_fee: before.supplied_fee + debt.interest_due,
            ..before
        }
    );

    // The collateral is split between the protocol harvester and the liquidator
    let protocol_collateral = chain::output_of(
        context,
        txid,
        &fixture.offer.harvester_auth().get_script_pubkey(),
        |_| true,
    )?;
    assert_eq!(
        protocol_collateral.explicit_asset(),
        fixture.assets.collateral
    );
    assert_eq!(protocol_collateral.explicit_amount(), fee);

    chain::output_of(context, txid, &chain::signer_script(context), |utxo| {
        utxo.explicit_asset() == fixture.assets.collateral
            && utxo.explicit_amount() == locked_collateral - fee
    })?;

    assert!(chain::signer_utxo(context, fixture.assets.lending_offer).is_err());

    Ok(())
}

#[simplex::test]
fn unlocks_when_third_party_liquidates(context: TestContext) -> anyhow::Result<()> {
    for offer_type in OfferType::ALL {
        let fixture = ActiveFixture::deploy(&context, offer_type)?;
        let price = low_price(&fixture.oracle, LIQUIDATION_TIME);

        assert_liquidated(&context, &fixture, price, LIQUIDATION_TIME)?;
    }

    Ok(())
}

#[simplex::test]
fn unlocks_when_third_party_liquidates_with_vault(context: TestContext) -> anyhow::Result<()> {
    for offer_type in OfferType::ALL {
        let fixture = ActiveFixture::deploy_with_vault(&context, offer_type, 0)?;
        let price = low_price(&fixture.oracle, LIQUIDATION_TIME);

        assert_liquidated(&context, &fixture, price, LIQUIDATION_TIME)?;
    }

    Ok(())
}

/// Without a liquidation fee the liquidator takes all the collateral and the protocol harvester
/// nothing.
#[simplex::test]
fn unlocks_without_liquidation_fee(context: TestContext) -> anyhow::Result<()> {
    let rates = Rates {
        liquidation_collateral_fee: 0,
        ..Rates::default()
    };
    let fixture = ActiveFixture::deploy_with_rates(&context, OfferType::Borrower, rates)?;
    assert_eq!(fixture.offer.liquidation_collateral_fee()?, 0);

    let txid = chain::broadcast(&context, &liquidation(&context, &fixture)?.tx)?;

    chain::output_of(&context, txid, &chain::signer_script(&context), |utxo| {
        utxo.explicit_asset() == fixture.assets.collateral
            && utxo.explicit_amount() == COLLATERAL_AMOUNT
    })?;
    assert!(
        context
            .get_default_provider()
            .fetch_scripthash_utxos(&fixture.offer.harvester_auth().get_script_pubkey())?
            .is_empty()
    );

    Ok(())
}

/// The offer is liquidatable from the price at which the debt reaches the liquidation share of
/// the collateral value down.
#[simplex::test]
fn unlocks_at_highest_liquidatable_price(context: TestContext) -> anyhow::Result<()> {
    let fixture = ActiveFixture::deploy(&context, OfferType::Borrower)?;

    let is_liquidatable = |price| -> anyhow::Result<bool> {
        Ok(fixture.offer.is_liquidatable(
            LIQUIDATION_TIME,
            CollateralPrice::with_decimals(price, DECIMALS)?,
        )?)
    };
    let mut highest = PRICE;
    while !is_liquidatable(highest)? {
        highest -= 1;
    }

    let valid_until = LIQUIDATION_TIME + PRICE_VALIDITY;

    let healthy = fixture.third_party_liquidation(
        &context,
        fixture.oracle.price(highest + 1, DECIMALS, valid_until),
        LIQUIDATION_TIME,
    )?;
    expect::rejects(&context, &healthy.tx, ThirdPartyLiquidation::OFFER_INPUT);

    let price = fixture.oracle.price(highest, DECIMALS, valid_until);
    assert_liquidated(&context, &fixture, price, LIQUIDATION_TIME)
}

// Price, Tick and Verifier

#[simplex::test]
fn rejects_expired_price(context: TestContext) -> anyhow::Result<()> {
    let fixture = ActiveFixture::deploy(&context, OfferType::Borrower)?;

    let liquidation = fixture.third_party_liquidation(
        &context,
        fixture.oracle.price(LOW_PRICE, DECIMALS, LIQUIDATION_TIME),
        LIQUIDATION_TIME,
    )?;

    expect::rejects(
        &context,
        &liquidation.tx,
        ThirdPartyLiquidation::OFFER_INPUT,
    );

    Ok(())
}

/// The liquidation repays the debt of an earlier time than the Tick tells, short of the interest
/// accrued since.
#[simplex::test]
fn rejects_debt_of_earlier_time(context: TestContext) -> anyhow::Result<()> {
    let fixture = ActiveFixture::deploy(&context, OfferType::Borrower)?;
    let later = LIQUIDATION_TIME + DAY;
    assert!(fixture.offer.debt_at(later)? != fixture.offer.debt_at(LIQUIDATION_TIME)?);

    let mut liquidation = liquidation(&context, &fixture)?;

    tamper::input_utxo(
        &mut liquidation.tx,
        ThirdPartyLiquidation::input(ThirdPartyLiquidationInput::Tick),
        fixture.oracle.tick(&context, later)?,
    );
    tamper::output(
        &mut liquidation.tx,
        ThirdPartyLiquidation::output(ThirdPartyLiquidationOutput::Tick),
        |output| output.amount = later,
    );

    expect::rejects(
        &context,
        &liquidation.tx,
        ThirdPartyLiquidation::OFFER_INPUT,
    );

    Ok(())
}

// Burns

#[simplex::test]
fn rejects_offer_not_burned(context: TestContext) -> anyhow::Result<()> {
    rejects_output_kept(&context, ThirdPartyLiquidationOutput::Offer)
}

#[simplex::test]
fn rejects_tick_not_burned(context: TestContext) -> anyhow::Result<()> {
    rejects_output_kept(&context, ThirdPartyLiquidationOutput::Tick)
}

#[simplex::test]
fn rejects_verifier_not_burned(context: TestContext) -> anyhow::Result<()> {
    rejects_output_kept(&context, ThirdPartyLiquidationOutput::Verifier)
}

/// `output` goes to the signer instead of being burned.
fn rejects_output_kept(
    context: &TestContext,
    output: ThirdPartyLiquidationOutput,
) -> anyhow::Result<()> {
    let fixture = ActiveFixture::deploy(context, OfferType::Borrower)?;
    let mut liquidation = liquidation(context, &fixture)?;

    tamper::output(
        &mut liquidation.tx,
        ThirdPartyLiquidation::output(output),
        |output| output.script_pubkey = chain::signer_script(context),
    );

    expect::rejects(context, &liquidation.tx, ThirdPartyLiquidation::OFFER_INPUT);

    Ok(())
}

// Vault

#[simplex::test]
fn rejects_short_vault_payment(context: TestContext) -> anyhow::Result<()> {
    for fixture in [
        ActiveFixture::deploy(&context, OfferType::Borrower)?,
        ActiveFixture::deploy_with_vault(&context, OfferType::Borrower, 0)?,
    ] {
        let mut liquidation = liquidation(&context, &fixture)?;

        tamper::shorten_output(
            &mut liquidation.tx,
            ThirdPartyLiquidation::output(ThirdPartyLiquidationOutput::Vault),
            chain::signer_script(&context),
        );

        expect::rejects(
            &context,
            &liquidation.tx,
            ThirdPartyLiquidation::OFFER_INPUT,
        );
    }

    Ok(())
}

/// The vault takes the whole debt but stays open to supplies.
#[simplex::test]
fn rejects_vault_not_finalized(context: TestContext) -> anyhow::Result<()> {
    let fixture = ActiveFixture::deploy(&context, OfferType::Borrower)?;
    let mut liquidation = liquidation(&context, &fixture)?;

    let unfinalized = LenderPrincipalVault::new(
        liquidation.vault.get_parameters(),
        LenderPrincipalVaultStorage {
            is_finalized: false,
            ..liquidation.vault.get_storage()
        },
        *liquidation.vault.get_network(),
    );

    tamper::output(
        &mut liquidation.tx,
        ThirdPartyLiquidation::output(ThirdPartyLiquidationOutput::Vault),
        |output| output.script_pubkey = unfinalized.get_script_pubkey(),
    );

    expect::rejects(
        &context,
        &liquidation.tx,
        ThirdPartyLiquidation::OFFER_INPUT,
    );

    Ok(())
}

/// The offer has a vault, and the witness claims it has none to pay the debt into a new one.
#[simplex::test]
fn rejects_second_vault(context: TestContext) -> anyhow::Result<()> {
    let fixture = ActiveFixture::deploy_with_vault(&context, OfferType::Borrower, 0)?;
    let mut liquidation = liquidation(&context, &fixture)?;

    offer_branch(
        &mut liquidation.tx,
        ThirdPartyLiquidation::OFFER_INPUT,
        &fixture.offer,
        LendingOfferWitnessBranch::ThirdPartyLiquidation {
            price: low_price(&fixture.oracle, LIQUIDATION_TIME),
            current_vault: None,
        },
    );

    expect::rejects(
        &context,
        &liquidation.tx,
        ThirdPartyLiquidation::OFFER_INPUT,
    );

    Ok(())
}

// Liquidation fee

#[simplex::test]
fn rejects_short_protocol_collateral(context: TestContext) -> anyhow::Result<()> {
    let fixture = ActiveFixture::deploy(&context, OfferType::Borrower)?;
    let mut liquidation = liquidation(&context, &fixture)?;

    tamper::shorten_output(
        &mut liquidation.tx,
        ThirdPartyLiquidation::output(ThirdPartyLiquidationOutput::ProtocolCollateral),
        chain::signer_script(&context),
    );

    expect::rejects(
        &context,
        &liquidation.tx,
        ThirdPartyLiquidation::OFFER_INPUT,
    );

    Ok(())
}

#[simplex::test]
fn rejects_protocol_collateral_not_to_harvester(context: TestContext) -> anyhow::Result<()> {
    let fixture = ActiveFixture::deploy(&context, OfferType::Borrower)?;
    let mut liquidation = liquidation(&context, &fixture)?;

    tamper::output(
        &mut liquidation.tx,
        ThirdPartyLiquidation::output(ThirdPartyLiquidationOutput::ProtocolCollateral),
        |output| output.script_pubkey = chain::signer_script(&context),
    );

    expect::rejects(
        &context,
        &liquidation.tx,
        ThirdPartyLiquidation::OFFER_INPUT,
    );

    Ok(())
}
