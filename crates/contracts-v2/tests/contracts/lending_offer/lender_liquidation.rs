use simplex::TestContext;

use lending_contracts_v2::lender_principal_vault::LenderPrincipalVaultStorage;
use lending_contracts_v2::lending_offer::LendingOfferWitnessBranch;
use lending_contracts_v2::lending_offer::OfferType;
use lending_contracts_v2::lending_offer::layout::{
    LenderLiquidationInput, LenderLiquidationOutput,
};

use crate::lending_offer::fixture::{
    ACCEPTANCE_TIME, ActiveFixture, DAY, LenderLiquidation, OFFER_DURATION, Rates, offer_branch,
};
use crate::support::{chain, expect, tamper};

/// The last moment of the offer term.
const END_TIME: u64 = ACCEPTANCE_TIME + OFFER_DURATION;
/// A day after the term.
const LIQUIDATION_TIME: u64 = END_TIME + DAY;

fn liquidation(
    context: &TestContext,
    fixture: &ActiveFixture,
) -> anyhow::Result<LenderLiquidation> {
    fixture.lender_liquidation(context, LIQUIDATION_TIME)
}

/// Broadcasts the lender liquidation of `fixture` at `now` and checks what it leaves on the
/// chain: the lender NFT and the offer burned, the collateral and the lender's share of the vault
/// with the lender, and the vault finalized with the protocol fee alone.
fn assert_liquidated(
    context: &TestContext,
    fixture: &ActiveFixture,
    now: u64,
) -> anyhow::Result<()> {
    let locked_collateral = fixture.offer.get_storage().locked_collateral()?;
    let vault_before = fixture
        .vault
        .as_ref()
        .map(|(vault, utxo)| -> anyhow::Result<_> {
            Ok((
                vault.get_storage(),
                utxo.explicit_amount(),
                vault.available_lender_shares()?,
            ))
        })
        .transpose()?;

    let liquidation = fixture.lender_liquidation(context, now)?;
    let txid = chain::broadcast(context, &liquidation.tx)?;
    let signer_script = chain::signer_script(context);

    for asset in [fixture.assets.lender_nft, fixture.assets.lending_offer] {
        assert!(
            chain::signer_utxo(context, asset).is_err(),
            "the lender liquidation burns {asset}"
        );
    }
    chain::output_of(context, txid, &signer_script, |utxo| {
        utxo.explicit_asset() == fixture.assets.collateral
            && utxo.explicit_amount() == locked_collateral
    })?;

    let Some((before, balance, shares)) = vault_before else {
        assert!(liquidation.vault.is_none());

        return Ok(());
    };

    chain::output_of(context, txid, &signer_script, |utxo| {
        utxo.explicit_asset() == fixture.assets.principal && utxo.explicit_amount() == shares
    })?;

    let Some(vault) = liquidation.vault else {
        // The lender's share was all the vault held
        assert_eq!(shares, balance);
        assert!(
            context
                .get_default_provider()
                .fetch_scripthash_utxos(
                    &fixture
                        .vault
                        .as_ref()
                        .expect("the offer has a vault")
                        .0
                        .get_script_pubkey()
                )?
                .is_empty()
        );

        return Ok(());
    };
    let vault_utxo = chain::output_of(context, txid, &vault.get_script_pubkey(), |_| true)?;
    assert_eq!(vault_utxo.explicit_amount(), balance - shares);
    assert_eq!(
        vault.get_storage(),
        LenderPrincipalVaultStorage {
            is_finalized: true,
            withdrawn_amount: before.withdrawn_amount + shares,
            ..before
        }
    );

    Ok(())
}

#[simplex::test]
#[ignore = "simplicity-lang 0.9 encodes the pruned program of a liquidation without a vault without maximal sharing, so the node rejects it"]
fn unlocks_when_lender_liquidates_after_term(context: TestContext) -> anyhow::Result<()> {
    for offer_type in OfferType::ALL {
        let fixture = ActiveFixture::deploy(&context, offer_type)?;

        assert_liquidated(&context, &fixture, LIQUIDATION_TIME)?;
    }

    Ok(())
}

/// The lender also takes its share of what the borrower repaid so far.
#[simplex::test]
fn unlocks_when_lender_liquidates_with_vault(context: TestContext) -> anyhow::Result<()> {
    for offer_type in OfferType::ALL {
        let fixture = ActiveFixture::deploy_with_vault(&context, offer_type, 100_000)?;

        assert_liquidated(&context, &fixture, LIQUIDATION_TIME)?;
    }

    Ok(())
}

/// Without a protocol fee the lender's share is all the vault holds, and the vault closes.
#[simplex::test]
fn unlocks_when_lender_liquidation_closes_vault(context: TestContext) -> anyhow::Result<()> {
    let rates = Rates {
        protocol_fee: 0,
        ..Rates::default()
    };
    let fixture = ActiveFixture::deploy_with_rates(&context, OfferType::Borrower, rates)?
        .with_vault(&context, 0)?;
    assert_eq!(
        fixture.current_vault().map(|vault| vault.supplied_fee > 0),
        Some(true)
    );

    assert_liquidated(&context, &fixture, LIQUIDATION_TIME)
}

/// The lender liquidates only once the term is over: not at its last moment, right after it.
#[simplex::test]
#[ignore = "simplicity-lang 0.9 encodes the pruned program of a liquidation without a vault without maximal sharing, so the node rejects it"]
fn unlocks_only_after_term(context: TestContext) -> anyhow::Result<()> {
    let fixture = ActiveFixture::deploy(&context, OfferType::Borrower)?;

    let within_term = fixture.lender_liquidation(&context, END_TIME)?;
    expect::rejects(&context, &within_term.tx, LenderLiquidation::OFFER_INPUT);

    assert_liquidated(&context, &fixture, END_TIME + 1)
}

// Lender NFT

/// Another NFT than the lender's is burned in its place.
#[simplex::test]
fn rejects_without_lender_nft(context: TestContext) -> anyhow::Result<()> {
    let fixture = ActiveFixture::deploy(&context, OfferType::Borrower)?;
    let other_nft = fixture.assets.harvester;

    let mut liquidation = liquidation(&context, &fixture)?;

    tamper::input_utxo(
        &mut liquidation.tx,
        LenderLiquidation::input(LenderLiquidationInput::LenderNft),
        chain::signer_utxo(&context, other_nft)?,
    );
    tamper::output(
        &mut liquidation.tx,
        LenderLiquidation::output(LenderLiquidationOutput::LenderNft),
        |output| output.asset = other_nft,
    );

    expect::rejects(&context, &liquidation.tx, LenderLiquidation::OFFER_INPUT);

    Ok(())
}

// Burns

#[simplex::test]
fn rejects_lender_nft_not_burned(context: TestContext) -> anyhow::Result<()> {
    rejects_output_kept(&context, LenderLiquidationOutput::LenderNft)
}

#[simplex::test]
fn rejects_offer_not_burned(context: TestContext) -> anyhow::Result<()> {
    rejects_output_kept(&context, LenderLiquidationOutput::Offer)
}

#[simplex::test]
fn rejects_tick_not_burned(context: TestContext) -> anyhow::Result<()> {
    rejects_output_kept(&context, LenderLiquidationOutput::Tick)
}

/// `output` goes to the signer instead of being burned.
fn rejects_output_kept(
    context: &TestContext,
    output: LenderLiquidationOutput,
) -> anyhow::Result<()> {
    let fixture = ActiveFixture::deploy(context, OfferType::Borrower)?;
    let mut liquidation = liquidation(context, &fixture)?;

    tamper::output(
        &mut liquidation.tx,
        LenderLiquidation::output(output),
        |output| output.script_pubkey = chain::signer_script(context),
    );

    expect::rejects(context, &liquidation.tx, LenderLiquidation::OFFER_INPUT);

    Ok(())
}

// Vault

/// The offer has a vault, and the witness claims it has none.
#[simplex::test]
fn rejects_vault_hidden(context: TestContext) -> anyhow::Result<()> {
    rejects_current_vault(&context, |_| None)
}

/// The witness names a vault state other than the one the spent vault holds.
#[simplex::test]
fn rejects_vault_of_other_state(context: TestContext) -> anyhow::Result<()> {
    rejects_current_vault(&context, |vault| {
        Some(LenderPrincipalVaultStorage {
            supplied_fee: vault.supplied_fee + 1,
            ..vault
        })
    })
}

/// The witness names the vault of the offer, but the transaction leaves the vault unspent and
/// pays the lender nothing from it.
#[simplex::test]
fn rejects_vault_not_spent(context: TestContext) -> anyhow::Result<()> {
    let mut fixture = ActiveFixture::deploy_with_vault(&context, OfferType::Borrower, 0)?;
    let current_vault = fixture.current_vault();

    // A liquidation built as if the offer had no vault
    fixture.vault = None;
    let mut liquidation = liquidation(&context, &fixture)?;

    offer_branch(
        &mut liquidation.tx,
        LenderLiquidation::OFFER_INPUT,
        &fixture.offer,
        LendingOfferWitnessBranch::LenderLiquidation { current_vault },
    );

    expect::rejects(&context, &liquidation.tx, LenderLiquidation::OFFER_INPUT);

    Ok(())
}

/// A valid liquidation of an offer with a vault, whose offer witness names the vault state
/// `current_vault` picks from the real one.
fn rejects_current_vault(
    context: &TestContext,
    current_vault: impl FnOnce(LenderPrincipalVaultStorage) -> Option<LenderPrincipalVaultStorage>,
) -> anyhow::Result<()> {
    let fixture = ActiveFixture::deploy_with_vault(context, OfferType::Borrower, 0)?;
    let vault = fixture.current_vault().expect("the offer has a vault");

    let mut liquidation = liquidation(context, &fixture)?;

    offer_branch(
        &mut liquidation.tx,
        LenderLiquidation::OFFER_INPUT,
        &fixture.offer,
        LendingOfferWitnessBranch::LenderLiquidation {
            current_vault: current_vault(vault),
        },
    );

    expect::rejects(context, &liquidation.tx, LenderLiquidation::OFFER_INPUT);

    Ok(())
}
