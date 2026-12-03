use simplex::TestContext;
use simplex::transaction::{FinalTransaction, PartialOutput};

use lending_contracts_v2::lending_offer::PriceWitness;
use lending_contracts_v2::lending_offer::layout::AcceptInput;
use lending_contracts_v2::price_oracle::SignedPrice;

use crate::lending_offer::fixture::{
    ACCEPTANCE_TIME, Accept, AcceptOutput, COLLATERAL_AMOUNT, Creator, PRINCIPAL_AMOUNT,
    PendingFixture,
};
use crate::support::oracle::{PRICE_FEED_ID, other_key};
use crate::support::{chain, expect, tamper};

const CREATORS: [Creator; 2] = [Creator::Borrower, Creator::Lender];

/// Prices carry 3 decimals.
const DECIMALS: u32 = 3;
/// One unit of the collateral is worth 1.5 of the principal. A price other than 1 tells the price
/// from its scale.
const PRICE: u64 = 1_500;
/// The price at which the debt at acceptance is exactly the liquidation share of the collateral
/// value: `1_000_000 * 100_000 * 1_000 == 80_000 * 2_000_000 * 625`.
const LIQUIDATION_PRICE: u64 = 625;
/// How long a price stays valid after the acceptance.
const PRICE_VALIDITY: u64 = 60;

/// A valid price at the acceptance time.
fn price(fixture: &PendingFixture) -> PriceWitness {
    fixture
        .oracle
        .price(PRICE, DECIMALS, ACCEPTANCE_TIME + PRICE_VALIDITY)
}

/// The accept of a pending offer of `creator` at the acceptance time with a valid price.
fn deploy_and_accept(
    context: &TestContext,
    creator: Creator,
) -> anyhow::Result<(PendingFixture, Accept)> {
    let fixture = PendingFixture::deploy(context, creator)?;
    let accept = fixture.accept(context, price(&fixture), ACCEPTANCE_TIME)?;

    Ok((fixture, accept))
}

/// Moves 1 of what output `output` holds to a new output of the signer, keeping the transaction
/// balanced.
fn shorten_output(context: &TestContext, tx: &mut FinalTransaction, output: usize) {
    let mut moved = None;

    tamper::output(tx, output, |output| {
        output.amount -= 1;
        moved = Some(output.asset);
    });

    tx.add_output(PartialOutput::new(
        chain::signer_script(context),
        1,
        moved.expect("the output was edited"),
    ));
}

#[simplex::test]
fn unlocks_when_borrower_offer_accepted(context: TestContext) -> anyhow::Result<()> {
    let (fixture, accept) = deploy_and_accept(&context, Creator::Borrower)?;
    let next = &accept.next;

    let txid = chain::broadcast(&context, &accept.tx)?;

    let offer = chain::output_of(&context, txid, &next.get_script_pubkey(), |_| true)?;
    assert_eq!(offer.explicit_asset(), fixture.assets.lending_offer);

    let collateral = chain::output_of(
        &context,
        txid,
        &next.script_auth().get_script_pubkey(),
        |_| true,
    )?;
    assert_eq!(collateral.explicit_asset(), fixture.assets.collateral);
    assert_eq!(collateral.explicit_amount(), COLLATERAL_AMOUNT);

    let principal = chain::output_of(
        &context,
        txid,
        &next.borrower_auth().get_script_pubkey(),
        |_| true,
    )?;
    assert_eq!(principal.explicit_asset(), fixture.assets.principal);
    assert_eq!(principal.explicit_amount(), PRINCIPAL_AMOUNT);

    // The lender keeps its NFT
    chain::signer_utxo(&context, fixture.assets.lender_nft)?;

    assert_eq!(
        next.get_storage(),
        fixture.offer.get_storage().with_acceptance(ACCEPTANCE_TIME)
    );

    Ok(())
}

#[simplex::test]
fn unlocks_when_lender_offer_accepted(context: TestContext) -> anyhow::Result<()> {
    let (fixture, accept) = deploy_and_accept(&context, Creator::Lender)?;
    let next = &accept.next;

    let txid = chain::broadcast(&context, &accept.tx)?;

    let offer = chain::output_of(&context, txid, &next.get_script_pubkey(), |_| true)?;
    assert_eq!(offer.explicit_asset(), fixture.assets.lending_offer);

    let collateral = chain::output_of(
        &context,
        txid,
        &next.script_auth().get_script_pubkey(),
        |_| true,
    )?;
    assert_eq!(collateral.explicit_asset(), fixture.assets.collateral);
    assert_eq!(collateral.explicit_amount(), COLLATERAL_AMOUNT);

    // The borrower keeps its NFT and takes the principal
    chain::signer_utxo(&context, fixture.assets.borrower_nft)?;
    chain::output_of(&context, txid, &chain::signer_script(&context), |utxo| {
        utxo.explicit_asset() == fixture.assets.principal
            && utxo.explicit_amount() == PRINCIPAL_AMOUNT
    })?;

    assert_eq!(
        next.get_storage(),
        fixture.offer.get_storage().with_acceptance(ACCEPTANCE_TIME)
    );

    Ok(())
}

/// The offer must be healthy right at the acceptance: at the liquidation price it is not.
#[simplex::test]
fn unlocks_when_price_just_above_liquidation(context: TestContext) -> anyhow::Result<()> {
    for creator in CREATORS {
        let fixture = PendingFixture::deploy(&context, creator)?;
        let valid_until = ACCEPTANCE_TIME + PRICE_VALIDITY;

        let unhealthy = fixture.accept(
            &context,
            fixture
                .oracle
                .price(LIQUIDATION_PRICE, DECIMALS, valid_until),
            ACCEPTANCE_TIME,
        )?;
        expect::rejects(&context, &unhealthy.tx, Accept::OFFER_INPUT);

        let healthy = fixture.accept(
            &context,
            fixture
                .oracle
                .price(LIQUIDATION_PRICE + 1, DECIMALS, valid_until),
            ACCEPTANCE_TIME,
        )?;
        expect::accepts(&context, &healthy.tx)?;
    }

    Ok(())
}

/// Only a pending offer can be accepted.
#[simplex::test]
fn rejects_accept_of_active_offer(context: TestContext) -> anyhow::Result<()> {
    for creator in CREATORS {
        let fixture =
            PendingFixture::deploy_with_state(&context, creator, |state| state.is_active = true)?;

        let accept = fixture.accept(&context, price(&fixture), ACCEPTANCE_TIME)?;

        expect::rejects(&context, &accept.tx, Accept::OFFER_INPUT);
    }

    Ok(())
}

// Price

#[simplex::test]
fn rejects_expired_price(context: TestContext) -> anyhow::Result<()> {
    for creator in CREATORS {
        let fixture = PendingFixture::deploy(&context, creator)?;

        let accept = fixture.accept(
            &context,
            fixture.oracle.price(PRICE, DECIMALS, ACCEPTANCE_TIME),
            ACCEPTANCE_TIME,
        )?;

        expect::rejects(&context, &accept.tx, Accept::OFFER_INPUT);
    }

    Ok(())
}

#[simplex::test]
fn rejects_price_of_other_feed(context: TestContext) -> anyhow::Result<()> {
    for creator in CREATORS {
        let fixture = PendingFixture::deploy(&context, creator)?;
        let oracle = &fixture.oracle;

        let price = oracle.signed(
            oracle.key(),
            PRICE_FEED_ID + 1,
            PRICE,
            DECIMALS,
            ACCEPTANCE_TIME + PRICE_VALIDITY,
        );
        let accept = fixture.accept(&context, price, ACCEPTANCE_TIME)?;

        expect::rejects(&context, &accept.tx, Accept::OFFER_INPUT);
    }

    Ok(())
}

/// A key the Verifier is not locked to signs the price.
#[simplex::test]
fn rejects_price_of_other_signer(context: TestContext) -> anyhow::Result<()> {
    for creator in CREATORS {
        let fixture = PendingFixture::deploy(&context, creator)?;

        let price = fixture.oracle.signed(
            &other_key(0x0b),
            PRICE_FEED_ID,
            PRICE,
            DECIMALS,
            ACCEPTANCE_TIME + PRICE_VALIDITY,
        );
        let accept = fixture.accept(&context, price, ACCEPTANCE_TIME)?;

        expect::rejects(&context, &accept.tx, Accept::OFFER_INPUT);
    }

    Ok(())
}

/// A price raised after the oracle signed it.
#[simplex::test]
fn rejects_price_not_signed(context: TestContext) -> anyhow::Result<()> {
    for creator in CREATORS {
        let fixture = PendingFixture::deploy(&context, creator)?;

        let signed = price(&fixture).signed_price;
        let mut data = *signed.get_price();
        data.price = 2 * PRICE;

        let price = PriceWitness {
            signed_price: SignedPrice::new(data, signed.get_signer(), signed.get_signature()),
            ..price(&fixture)
        };
        let accept = fixture.accept(&context, price, ACCEPTANCE_TIME)?;

        expect::rejects(&context, &accept.tx, Accept::OFFER_INPUT);
    }

    Ok(())
}

/// The witness names a Verifier the oracle key does not lock.
#[simplex::test]
fn rejects_other_verifier_tapleaf(context: TestContext) -> anyhow::Result<()> {
    for creator in CREATORS {
        let fixture = PendingFixture::deploy(&context, creator)?;

        let price = PriceWitness {
            verifier_tapleaf_hash: [0; 32],
            ..price(&fixture)
        };
        let accept = fixture.accept(&context, price, ACCEPTANCE_TIME)?;

        expect::rejects(&context, &accept.tx, Accept::OFFER_INPUT);
    }

    Ok(())
}

// Tick and Verifier

/// The Tick tells another time than the acceptance time in the new state.
#[simplex::test]
fn rejects_tick_of_other_time(context: TestContext) -> anyhow::Result<()> {
    for creator in CREATORS {
        let fixture = PendingFixture::deploy(&context, creator)?;
        let later = ACCEPTANCE_TIME + 1;

        let mut accept = fixture.accept(&context, price(&fixture), ACCEPTANCE_TIME)?;
        let output = accept.output(AcceptOutput::Tick);

        tamper::input_utxo(
            &mut accept.tx,
            Accept::input(AcceptInput::Tick),
            fixture.oracle.tick(&context, later)?,
        );
        tamper::output(&mut accept.tx, output, |output| output.amount = later);

        expect::rejects(&context, &accept.tx, Accept::OFFER_INPUT);
    }

    Ok(())
}

#[simplex::test]
fn rejects_tick_of_other_asset(context: TestContext) -> anyhow::Result<()> {
    for creator in CREATORS {
        let fixture = PendingFixture::deploy(&context, creator)?;
        let other_asset = chain::issue_asset(&context, ACCEPTANCE_TIME)?;

        let mut accept = fixture.accept(&context, price(&fixture), ACCEPTANCE_TIME)?;
        let output = accept.output(AcceptOutput::Tick);

        tamper::input_utxo(
            &mut accept.tx,
            Accept::input(AcceptInput::Tick),
            chain::signer_utxo(&context, other_asset)?,
        );
        tamper::output(&mut accept.tx, output, |output| output.asset = other_asset);

        expect::rejects(&context, &accept.tx, Accept::OFFER_INPUT);
    }

    Ok(())
}

#[simplex::test]
fn rejects_swapped_tick_and_verifier(context: TestContext) -> anyhow::Result<()> {
    for creator in CREATORS {
        let (_fixture, mut accept) = deploy_and_accept(&context, creator)?;

        tamper::swap_inputs(
            &mut accept.tx,
            Accept::input(AcceptInput::Tick),
            Accept::input(AcceptInput::Verifier),
        );

        expect::rejects(&context, &accept.tx, Accept::OFFER_INPUT);
    }

    Ok(())
}

#[simplex::test]
fn rejects_tick_not_burned(context: TestContext) -> anyhow::Result<()> {
    for creator in CREATORS {
        let (_fixture, mut accept) = deploy_and_accept(&context, creator)?;
        let output = accept.output(AcceptOutput::Tick);

        tamper::output(&mut accept.tx, output, |output| {
            output.script_pubkey = chain::signer_script(&context);
        });

        expect::rejects(&context, &accept.tx, Accept::OFFER_INPUT);
    }

    Ok(())
}

#[simplex::test]
fn rejects_verifier_not_burned(context: TestContext) -> anyhow::Result<()> {
    for creator in CREATORS {
        let (_fixture, mut accept) = deploy_and_accept(&context, creator)?;
        let output = accept.output(AcceptOutput::Verifier);

        tamper::output(&mut accept.tx, output, |output| {
            output.script_pubkey = chain::signer_script(&context);
        });

        expect::rejects(&context, &accept.tx, Accept::OFFER_INPUT);
    }

    Ok(())
}

// Outputs

#[simplex::test]
fn rejects_counterparty_nft_burned(context: TestContext) -> anyhow::Result<()> {
    for creator in CREATORS {
        let (_fixture, mut accept) = deploy_and_accept(&context, creator)?;
        let output = accept.output(AcceptOutput::CounterpartyNft);

        tamper::output(&mut accept.tx, output, |output| {
            output.script_pubkey = chain::burn_script();
        });

        expect::rejects(&context, &accept.tx, Accept::OFFER_INPUT);
    }

    Ok(())
}

/// The offer stays at its pending script instead of moving to the accepted state.
#[simplex::test]
fn rejects_offer_in_pending_state(context: TestContext) -> anyhow::Result<()> {
    for creator in CREATORS {
        let (fixture, mut accept) = deploy_and_accept(&context, creator)?;
        let output = accept.output(AcceptOutput::Offer);

        tamper::output(&mut accept.tx, output, |output| {
            output.script_pubkey = fixture.offer.get_script_pubkey();
        });

        expect::rejects(&context, &accept.tx, Accept::OFFER_INPUT);
    }

    Ok(())
}

#[simplex::test]
fn rejects_short_collateral(context: TestContext) -> anyhow::Result<()> {
    for creator in CREATORS {
        let (_fixture, mut accept) = deploy_and_accept(&context, creator)?;
        let output = accept.output(AcceptOutput::Collateral);

        shorten_output(&context, &mut accept.tx, output);

        expect::rejects(&context, &accept.tx, Accept::OFFER_INPUT);
    }

    Ok(())
}

/// The collateral stays under the ScriptAuth of the pending offer, which nothing can unlock any
/// more.
#[simplex::test]
fn rejects_collateral_under_pending_offer(context: TestContext) -> anyhow::Result<()> {
    for creator in CREATORS {
        let (fixture, mut accept) = deploy_and_accept(&context, creator)?;
        let output = accept.output(AcceptOutput::Collateral);

        tamper::output(&mut accept.tx, output, |output| {
            output.script_pubkey = fixture.offer.script_auth().get_script_pubkey();
        });

        expect::rejects(&context, &accept.tx, Accept::OFFER_INPUT);
    }

    Ok(())
}

#[simplex::test]
fn rejects_swapped_offer_and_collateral(context: TestContext) -> anyhow::Result<()> {
    for creator in CREATORS {
        let (_fixture, mut accept) = deploy_and_accept(&context, creator)?;
        let offer = accept.output(AcceptOutput::Offer);
        let collateral = accept.output(AcceptOutput::Collateral);

        tamper::swap_outputs(&mut accept.tx, offer, collateral);

        expect::rejects(&context, &accept.tx, Accept::OFFER_INPUT);
    }

    Ok(())
}

// Principal of a borrower offer

#[simplex::test]
fn rejects_principal_not_to_borrower_auth(context: TestContext) -> anyhow::Result<()> {
    let (_fixture, mut accept) = deploy_and_accept(&context, Creator::Borrower)?;
    let output = accept.output(AcceptOutput::BorrowerPrincipal);

    tamper::output(&mut accept.tx, output, |output| {
        output.script_pubkey = chain::signer_script(&context);
    });

    expect::rejects(&context, &accept.tx, Accept::OFFER_INPUT);

    Ok(())
}

#[simplex::test]
fn rejects_short_principal(context: TestContext) -> anyhow::Result<()> {
    let (_fixture, mut accept) = deploy_and_accept(&context, Creator::Borrower)?;
    let output = accept.output(AcceptOutput::BorrowerPrincipal);

    shorten_output(&context, &mut accept.tx, output);

    expect::rejects(&context, &accept.tx, Accept::OFFER_INPUT);

    Ok(())
}
