use simplex::TestContext;

use lending_contracts_v2::lending_offer::OfferType;
use lending_contracts_v2::lending_offer::layout::{CancelInput, CancelOutput};

use crate::lending_offer::fixture::{Cancel, PendingFixture};
use crate::support::{chain, expect, tamper};

#[simplex::test]
fn unlocks_when_offer_cancelled(context: TestContext) -> anyhow::Result<()> {
    for offer_type in OfferType::ALL {
        let fixture = PendingFixture::deploy(&context, offer_type)?;
        let (locked_asset, locked_amount) = fixture.locked();

        let txid = chain::broadcast(&context, &fixture.cancel(&context)?.tx)?;

        for asset in [
            fixture.assets.lending_offer,
            fixture.creator_nft(),
            fixture.counterparty_nft(),
        ] {
            assert!(
                chain::signer_utxo(&context, asset).is_err(),
                "the cancel burns {asset}"
            );
        }

        // The creator takes the locked asset back
        chain::output_of(&context, txid, &chain::signer_script(&context), |utxo| {
            utxo.explicit_asset() == locked_asset && utxo.explicit_amount() == locked_amount
        })?;
    }

    Ok(())
}

/// Only a pending offer can be cancelled.
#[simplex::test]
fn rejects_cancel_of_active_offer(context: TestContext) -> anyhow::Result<()> {
    for offer_type in OfferType::ALL {
        let fixture = PendingFixture::deploy_with_state(&context, offer_type, |state| {
            state.is_active = true
        })?;

        let cancel = fixture.cancel(&context)?;

        expect::rejects(&context, &cancel.tx, Cancel::OFFER_INPUT);
    }

    Ok(())
}

// Creator NFT

/// Another NFT than the creator's is burned in its place.
#[simplex::test]
fn rejects_without_creator_nft(context: TestContext) -> anyhow::Result<()> {
    for offer_type in OfferType::ALL {
        let fixture = PendingFixture::deploy(&context, offer_type)?;
        let other_nft = fixture.assets.harvester;

        let mut cancel = fixture.cancel(&context)?;

        tamper::input_utxo(
            &mut cancel.tx,
            Cancel::input(CancelInput::CreatorNft),
            chain::signer_utxo(&context, other_nft)?,
        );
        tamper::output(
            &mut cancel.tx,
            Cancel::output(CancelOutput::CreatorNft),
            |output| output.asset = other_nft,
        );

        expect::rejects(&context, &cancel.tx, Cancel::OFFER_INPUT);
    }

    Ok(())
}

#[simplex::test]
fn rejects_swapped_creator_nft_and_offer(context: TestContext) -> anyhow::Result<()> {
    for offer_type in OfferType::ALL {
        let fixture = PendingFixture::deploy(&context, offer_type)?;
        let mut cancel = fixture.cancel(&context)?;

        tamper::swap_inputs(
            &mut cancel.tx,
            Cancel::input(CancelInput::CreatorNft),
            Cancel::OFFER_INPUT,
        );

        // The offer runs at the position of the creator NFT
        expect::rejects(&context, &cancel.tx, Cancel::input(CancelInput::CreatorNft));
    }

    Ok(())
}

// Burns

#[simplex::test]
fn rejects_offer_not_burned(context: TestContext) -> anyhow::Result<()> {
    rejects_output_kept(&context, CancelOutput::Offer)
}

#[simplex::test]
fn rejects_creator_nft_not_burned(context: TestContext) -> anyhow::Result<()> {
    rejects_output_kept(&context, CancelOutput::CreatorNft)
}

#[simplex::test]
fn rejects_counterparty_nft_not_burned(context: TestContext) -> anyhow::Result<()> {
    rejects_output_kept(&context, CancelOutput::CounterpartyNft)
}

/// `output` goes to the signer instead of being burned.
fn rejects_output_kept(context: &TestContext, output: CancelOutput) -> anyhow::Result<()> {
    for offer_type in OfferType::ALL {
        let fixture = PendingFixture::deploy(context, offer_type)?;
        let mut cancel = fixture.cancel(context)?;

        tamper::output(&mut cancel.tx, Cancel::output(output), |output| {
            output.script_pubkey = chain::signer_script(context);
        });

        expect::rejects(context, &cancel.tx, Cancel::OFFER_INPUT);
    }

    Ok(())
}

// UTXOs under the ScriptAuth

/// Another NFT under the ScriptAuth of the offer stands for the counterparty NFT.
#[simplex::test]
fn rejects_other_counterparty_nft(context: TestContext) -> anyhow::Result<()> {
    for offer_type in OfferType::ALL {
        let fixture = PendingFixture::deploy(&context, offer_type)?;
        let other_nft = fixture.assets.harvester;
        let other_utxo = fixture.script_auth_utxo(&context, 1, other_nft)?;

        let mut cancel = fixture.cancel(&context)?;

        tamper::input_utxo(
            &mut cancel.tx,
            Cancel::input(CancelInput::CounterpartyNft),
            other_utxo,
        );
        tamper::output(
            &mut cancel.tx,
            Cancel::output(CancelOutput::CounterpartyNft),
            |output| output.asset = other_nft,
        );

        expect::rejects(&context, &cancel.tx, Cancel::OFFER_INPUT);
    }

    Ok(())
}

/// The locked asset is spent from a UTXO under the ScriptAuth of the offer that holds less.
#[simplex::test]
fn rejects_short_locked_asset(context: TestContext) -> anyhow::Result<()> {
    for offer_type in OfferType::ALL {
        let fixture = PendingFixture::deploy(&context, offer_type)?;
        let (locked_asset, locked_amount) = fixture.locked();
        let short_utxo = fixture.script_auth_utxo(&context, locked_amount - 1, locked_asset)?;

        let mut cancel = fixture.cancel(&context)?;
        let refund = cancel.tx.outputs_mut().len() - 1;

        tamper::input_utxo(
            &mut cancel.tx,
            Cancel::input(CancelInput::LockedAsset),
            short_utxo,
        );
        tamper::output(&mut cancel.tx, refund, |output| output.amount -= 1);

        expect::rejects(&context, &cancel.tx, Cancel::OFFER_INPUT);
    }

    Ok(())
}

/// The locked asset is spent from a UTXO under the ScriptAuth of the offer that holds the other
/// asset of the offer.
#[simplex::test]
fn rejects_locked_asset_of_other_asset(context: TestContext) -> anyhow::Result<()> {
    for offer_type in OfferType::ALL {
        let fixture = PendingFixture::deploy(&context, offer_type)?;
        let (locked_asset, locked_amount) = fixture.locked();
        let other_asset = if locked_asset == fixture.assets.collateral {
            fixture.assets.principal
        } else {
            fixture.assets.collateral
        };
        let other_utxo = fixture.script_auth_utxo(&context, locked_amount, other_asset)?;

        let mut cancel = fixture.cancel(&context)?;
        let refund = cancel.tx.outputs_mut().len() - 1;

        tamper::input_utxo(
            &mut cancel.tx,
            Cancel::input(CancelInput::LockedAsset),
            other_utxo,
        );
        tamper::output(&mut cancel.tx, refund, |output| output.asset = other_asset);

        expect::rejects(&context, &cancel.tx, Cancel::OFFER_INPUT);
    }

    Ok(())
}
