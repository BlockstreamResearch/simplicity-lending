use simplex::either::Either::{Left, Right};
use simplex::fuzz::proptest::prelude::{Just, Strategy, any, prop_oneof};
use simplex::fuzz::{FuzzProgramValues, Scenario};
use simplex::simplicityhl::elements::AssetId;
use simplex::transaction::partial_input::IssuanceInput;
use simplex::transaction::{FinalTransaction, NativeSignature, PartialInput, PartialOutput};
use simplex::{FuzzMode, TestContext};

use lending_contracts_v2::artifacts::contracts::account::lending_account::LendingAccountProgram;
use lending_contracts_v2::artifacts::contracts::account::lending_account::derived_lending_account::{
    LendingAccountArguments, LendingAccountWitness,
};
use lending_contracts_v2::lending_account::layout::{OfferCreationInput, OfferCreationOutput};
use lending_contracts_v2::lending_account::{
    LendingAccountWitnessBranch, OfferCreationParamsTuple, OfferMetadata,
};
use lending_contracts_v2::lending_offer::{LendingOffer, OfferTerms, OfferType};

use crate::lending_account::fixture::{self, Creation, Fixture, Supply, terms};
use crate::support::{chain, expect, fuzz, tamper};

/// The inputs that issue an NFT, each with the output that takes it.
const ISSUANCES: [(OfferCreationInput, OfferCreationOutput); 3] = [
    (
        OfferCreationInput::AccountAuth,
        OfferCreationOutput::CreatorNft,
    ),
    (
        OfferCreationInput::LendingAccount,
        OfferCreationOutput::CounterpartyNft,
    ),
    (OfferCreationInput::Funding, OfferCreationOutput::Offer),
];

fn other_type(offer_type: OfferType) -> OfferType {
    match offer_type {
        OfferType::Borrower => OfferType::Lender,
        OfferType::Lender => OfferType::Borrower,
    }
}

/// The asset the input at `input` of `tx` issues.
fn issued_asset(tx: &FinalTransaction, input: usize) -> AssetId {
    tx.inputs()[input]
        .get_issuance_details()
        .expect("the input issues an asset")
        .asset_id
}

#[track_caller]
fn rejects(context: &TestContext, tx: &FinalTransaction) {
    expect::rejects(context, tx, Creation::ACCOUNT_INPUT);
}

/// Asserts that the account rejects its offer creation of each type after `edit`.
#[track_caller]
fn rejects_after(
    context: &TestContext,
    fixture: &Fixture,
    mut edit: impl FnMut(&mut FinalTransaction, OfferType) -> anyhow::Result<()>,
) -> anyhow::Result<()> {
    for offer_type in OfferType::ALL {
        let mut tx = fixture.creation(context, offer_type)?.tx;
        edit(&mut tx, offer_type)?;

        rejects(context, &tx);
    }

    Ok(())
}

// Accepted creations

#[simplex::test]
fn unlocks_when_offer_created(context: TestContext) -> anyhow::Result<()> {
    for offer_type in OfferType::ALL {
        let mut fixture = Fixture::deploy(&context)?;
        let creation = fixture.creation(&context, offer_type)?;
        let txid = fixture.create(&context, &creation)?;

        let locked_asset = fixture.locked_asset(offer_type);
        let script_auth = creation.offer.script_auth().get_script_pubkey();

        // The pending offer, the counterparty NFT and the locked asset under its ScriptAuth, and
        // the creator NFT with the creator
        chain::output_of(
            &context,
            txid,
            &creation.offer.get_script_pubkey(),
            |utxo| utxo.explicit_asset() == creation.offer.get_lending_offer_asset_id(),
        )?;
        chain::output_of(&context, txid, &script_auth, |utxo| {
            utxo.explicit_asset() == creation.counterparty_nft
        })?;
        chain::output_of(&context, txid, &script_auth, |utxo| {
            utxo.explicit_asset() == locked_asset
                && utxo.explicit_amount() == creation.terms.locked_amount()
        })?;
        chain::output_of(&context, txid, &chain::signer_script(&context), |utxo| {
            utxo.explicit_asset() == creation.creator_nft
        })?;
    }

    Ok(())
}

/// The account moves on unchanged, so it creates offer after offer.
#[simplex::test]
fn unlocks_again_from_recreated_account(context: TestContext) -> anyhow::Result<()> {
    let mut fixture = Fixture::deploy(&context)?;

    for offer_type in [OfferType::Borrower, OfferType::Lender, OfferType::Borrower] {
        let creation = fixture.creation(&context, offer_type)?;
        fixture.create(&context, &creation)?;
    }

    Ok(())
}

/// The terms may have no interest and the longest duration.
#[simplex::test]
fn unlocks_at_term_edges(context: TestContext) -> anyhow::Result<()> {
    let mut fixture = Fixture::deploy(&context)?;

    for offer_type in OfferType::ALL {
        for terms in [
            OfferTerms {
                interest_rate: 0,
                ..terms(offer_type)
            },
            OfferTerms {
                offer_duration: OfferTerms::MAX_OFFER_DURATION,
                ..terms(offer_type)
            },
        ] {
            let creation = fixture.creation_with_terms(&context, terms)?;
            fixture.create(&context, &creation)?;
        }
    }

    Ok(())
}

/// The inputs and outputs after the layout are free: here the locked asset comes from another
/// input than the funding one.
#[simplex::test]
fn unlocks_with_more_funding(context: TestContext) -> anyhow::Result<()> {
    let mut fixture = Fixture::deploy(&context)?;

    for offer_type in OfferType::ALL {
        let creation = fixture.creation_with_more_funding(&context, offer_type)?;
        fixture.create(&context, &creation)?;
    }

    Ok(())
}

/// The account keeps however many units of its asset it holds.
#[simplex::test]
fn unlocks_with_account_of_more_units(context: TestContext) -> anyhow::Result<()> {
    let fixture = Fixture::deploy_with_supply(
        &context,
        Supply {
            account_auth: 1,
            account: 2,
        },
    )?;

    let mut tx = fixture.creation(&context, OfferType::Borrower)?.tx;
    tamper::output(
        &mut tx,
        Creation::output(OfferCreationOutput::LendingAccount),
        |output| output.amount = 2,
    );

    expect::accepts(&context, &tx)
}

// Account

/// The account runs only at its position of the layout.
#[simplex::test]
fn rejects_account_at_other_input(context: TestContext) -> anyhow::Result<()> {
    let fixture = Fixture::deploy(&context)?;

    for offer_type in OfferType::ALL {
        let mut tx = fixture.creation(&context, offer_type)?.tx;
        tamper::swap_inputs(
            &mut tx,
            Creation::input(OfferCreationInput::AccountAuth),
            Creation::ACCOUNT_INPUT,
        );

        expect::rejects(
            &context,
            &tx,
            Creation::input(OfferCreationInput::AccountAuth),
        );
    }

    Ok(())
}

/// The account moves on at its own script.
#[simplex::test]
fn rejects_account_to_other_script(context: TestContext) -> anyhow::Result<()> {
    let fixture = Fixture::deploy(&context)?;
    let signer_script = chain::signer_script(&context);

    rejects_after(&context, &fixture, |tx, _| {
        tamper::output(
            tx,
            Creation::output(OfferCreationOutput::LendingAccount),
            |output| output.script_pubkey = signer_script.clone(),
        );

        Ok(())
    })
}

/// The account moves on holding the account asset.
#[simplex::test]
fn rejects_account_of_other_asset(context: TestContext) -> anyhow::Result<()> {
    let fixture = Fixture::deploy(&context)?;
    let signer_script = chain::signer_script(&context);

    rejects_after(&context, &fixture, |tx, _| {
        tamper::output_asset(
            tx,
            Creation::output(OfferCreationOutput::LendingAccount),
            &chain::signer_utxo(&context, fixture.harvester)?,
            signer_script.clone(),
        );

        Ok(())
    })
}

/// The account moves on holding all of its asset it held.
#[simplex::test]
fn rejects_account_short(context: TestContext) -> anyhow::Result<()> {
    let fixture = Fixture::deploy_with_supply(
        &context,
        Supply {
            account_auth: 1,
            account: 2,
        },
    )?;
    let account_asset = fixture.account.get_account_asset_id();

    // The SDK recreates the account with one unit, the other goes to the signer
    let mut tx = fixture.creation(&context, OfferType::Borrower)?.tx;
    tx.add_output(PartialOutput::new(
        chain::signer_script(&context),
        1,
        account_asset,
    ));

    rejects(&context, &tx);

    Ok(())
}

// Account auth

/// The account auth input holds the account asset.
#[simplex::test]
fn rejects_auth_of_other_asset(context: TestContext) -> anyhow::Result<()> {
    let fixture = Fixture::deploy(&context)?;

    for offer_type in OfferType::ALL {
        let other_auth = chain::signer_utxo(&context, fixture.harvester)?;
        let creation = fixture.creation_with_utxos(&context, offer_type, |utxos| {
            utxos.account_auth = other_auth;
        })?;

        // The other asset moves on in place of the account auth
        let mut tx = creation.tx;
        tamper::output(
            &mut tx,
            Creation::output(OfferCreationOutput::AccountAuth),
            |output| output.asset = fixture.harvester,
        );

        rejects(&context, &tx);
    }

    Ok(())
}

/// The account auth input holds exactly one unit of the account asset.
#[simplex::test]
fn rejects_auth_of_two_units(context: TestContext) -> anyhow::Result<()> {
    let fixture = Fixture::deploy_with_supply(
        &context,
        Supply {
            account_auth: 2,
            account: 1,
        },
    )?;

    rejects_after(&context, &fixture, |tx, _| {
        tamper::output(
            tx,
            Creation::output(OfferCreationOutput::AccountAuth),
            |output| output.amount = 2,
        );

        Ok(())
    })
}

/// The account auth moves on holding the account asset.
#[simplex::test]
fn rejects_auth_output_of_other_asset(context: TestContext) -> anyhow::Result<()> {
    let fixture = Fixture::deploy(&context)?;
    let signer_script = chain::signer_script(&context);

    rejects_after(&context, &fixture, |tx, _| {
        tamper::output_asset(
            tx,
            Creation::output(OfferCreationOutput::AccountAuth),
            &chain::signer_utxo(&context, fixture.harvester)?,
            signer_script.clone(),
        );

        Ok(())
    })
}

/// The account auth is not burned.
#[simplex::test]
fn rejects_auth_burned(context: TestContext) -> anyhow::Result<()> {
    let fixture = Fixture::deploy(&context)?;

    rejects_after(&context, &fixture, |tx, _| {
        tamper::output(
            tx,
            Creation::output(OfferCreationOutput::AccountAuth),
            |output| output.script_pubkey = chain::burn_script(),
        );

        Ok(())
    })
}

// Issuances

/// Each NFT is issued once: one unit, not more.
#[simplex::test]
fn rejects_nft_issued_twice(context: TestContext) -> anyhow::Result<()> {
    let fixture = Fixture::deploy(&context)?;
    let signer_script = chain::signer_script(&context);

    for (input, _) in ISSUANCES {
        let input = Creation::input(input);

        rejects_after(&context, &fixture, |tx, _| {
            let asset = issued_asset(tx, input);

            tamper::issuance(tx, input, |issuance| {
                if let Some(IssuanceInput::Issuance {
                    issuance_amount, ..
                }) = issuance
                {
                    *issuance_amount = 2;
                }
            });
            tx.add_output(PartialOutput::new(signer_script.clone(), 1, asset));

            Ok(())
        })?;
    }

    Ok(())
}

/// No NFT comes with a reissuance token, so nobody issues it again.
#[simplex::test]
fn rejects_nft_with_reissuance_token(context: TestContext) -> anyhow::Result<()> {
    let fixture = Fixture::deploy(&context)?;
    let signer_script = chain::signer_script(&context);

    for (input, _) in ISSUANCES {
        let input = Creation::input(input);

        rejects_after(&context, &fixture, |tx, _| {
            tamper::issuance(tx, input, |issuance| {
                if let Some(IssuanceInput::Issuance {
                    inflation_amount, ..
                }) = issuance
                {
                    *inflation_amount = 1;
                }
            });
            let token = tx.inputs()[input]
                .get_issuance_details()
                .expect("the input issues an asset")
                .inflation_asset_id;
            tx.add_output(PartialOutput::new(signer_script.clone(), 1, token));

            Ok(())
        })?;
    }

    Ok(())
}

/// Each NFT is issued by its own input of the layout, not by another one.
#[simplex::test]
fn rejects_nft_issued_elsewhere(context: TestContext) -> anyhow::Result<()> {
    let fixture = Fixture::deploy(&context)?;

    for (input, output) in ISSUANCES {
        let input = Creation::input(input);

        rejects_after(&context, &fixture, |tx, _| {
            tamper::issuance(tx, input, |issuance| *issuance = None);

            // A later input issues the NFT the output holds
            let issuing = chain::fund_signer(&context, 10_000)?;
            let issued = tx.add_issuance_input(
                PartialInput::new(issuing),
                IssuanceInput::new_issuance(1, 0, [0; 32]),
                Some(NativeSignature::Ecdsa),
            );
            tamper::output(tx, Creation::output(output), |output| {
                output.asset = issued.asset_id
            });

            Ok(())
        })?;
    }

    Ok(())
}

// Creator and counterparty NFTs

/// The creator NFT output holds the NFT the account auth input issues.
#[simplex::test]
fn rejects_creator_nft_of_other_asset(context: TestContext) -> anyhow::Result<()> {
    let fixture = Fixture::deploy(&context)?;
    let signer_script = chain::signer_script(&context);

    rejects_after(&context, &fixture, |tx, _| {
        tamper::output_asset(
            tx,
            Creation::output(OfferCreationOutput::CreatorNft),
            &chain::signer_utxo(&context, fixture.harvester)?,
            signer_script.clone(),
        );

        Ok(())
    })
}

/// The creator NFT is not burned.
#[simplex::test]
fn rejects_creator_nft_burned(context: TestContext) -> anyhow::Result<()> {
    let fixture = Fixture::deploy(&context)?;

    rejects_after(&context, &fixture, |tx, _| {
        tamper::output(
            tx,
            Creation::output(OfferCreationOutput::CreatorNft),
            |output| output.script_pubkey = chain::burn_script(),
        );

        Ok(())
    })
}

/// The counterparty NFT output holds the NFT the account input issues.
#[simplex::test]
fn rejects_counterparty_nft_of_other_asset(context: TestContext) -> anyhow::Result<()> {
    let fixture = Fixture::deploy(&context)?;
    let signer_script = chain::signer_script(&context);

    rejects_after(&context, &fixture, |tx, _| {
        tamper::output_asset(
            tx,
            Creation::output(OfferCreationOutput::CounterpartyNft),
            &chain::signer_utxo(&context, fixture.harvester)?,
            signer_script.clone(),
        );

        Ok(())
    })
}

/// The counterparty NFT is locked under the ScriptAuth of the offer.
#[simplex::test]
fn rejects_counterparty_nft_outside_script_auth(context: TestContext) -> anyhow::Result<()> {
    let fixture = Fixture::deploy(&context)?;
    let signer_script = chain::signer_script(&context);

    rejects_after(&context, &fixture, |tx, _| {
        tamper::output(
            tx,
            Creation::output(OfferCreationOutput::CounterpartyNft),
            |output| output.script_pubkey = signer_script.clone(),
        );

        Ok(())
    })
}

// Locked asset

/// The creator locks the collateral in a borrower offer and the principal in a lender offer.
#[simplex::test]
fn rejects_locked_asset_of_other_asset(context: TestContext) -> anyhow::Result<()> {
    let fixture = Fixture::deploy(&context)?;
    let signer_script = chain::signer_script(&context);

    rejects_after(&context, &fixture, |tx, offer_type| {
        let locked = Creation::output(OfferCreationOutput::LockedAsset);
        let (amount, asset) = (tx.outputs()[locked].amount, tx.outputs()[locked].asset);
        let other_asset = fixture.other_asset(offer_type);
        let other = chain::largest_signer_utxo(&context, other_asset)?;

        // The other asset is locked in the same amount, the locked asset goes back to the signer
        tamper::output(tx, locked, |output| output.asset = other_asset);
        tx.add_input(
            PartialInput::new(other.clone()),
            Some(NativeSignature::Ecdsa),
        );
        tx.add_output(PartialOutput::new(
            signer_script.clone(),
            other.explicit_amount() - amount,
            other_asset,
        ));
        tx.add_output(PartialOutput::new(signer_script.clone(), amount, asset));

        Ok(())
    })
}

/// The creator locks some of the asset.
#[simplex::test]
fn rejects_nothing_locked(context: TestContext) -> anyhow::Result<()> {
    let fixture = Fixture::deploy(&context)?;
    let signer_script = chain::signer_script(&context);

    rejects_after(&context, &fixture, |tx, _| {
        let locked = Creation::output(OfferCreationOutput::LockedAsset);
        let (amount, asset) = (tx.outputs()[locked].amount, tx.outputs()[locked].asset);

        tamper::output(tx, locked, |output| output.amount = 0);
        tx.add_output(PartialOutput::new(signer_script.clone(), amount, asset));

        Ok(())
    })
}

/// The locked asset is locked under the ScriptAuth of the offer.
#[simplex::test]
fn rejects_locked_asset_outside_script_auth(context: TestContext) -> anyhow::Result<()> {
    let fixture = Fixture::deploy(&context)?;
    let signer_script = chain::signer_script(&context);

    rejects_after(&context, &fixture, |tx, _| {
        tamper::output(
            tx,
            Creation::output(OfferCreationOutput::LockedAsset),
            |output| output.script_pubkey = signer_script.clone(),
        );

        Ok(())
    })
}

// Offer

/// The offer output holds the NFT the funding input issues.
#[simplex::test]
fn rejects_offer_of_other_asset(context: TestContext) -> anyhow::Result<()> {
    let fixture = Fixture::deploy(&context)?;
    let signer_script = chain::signer_script(&context);

    rejects_after(&context, &fixture, |tx, _| {
        tamper::output_asset(
            tx,
            Creation::output(OfferCreationOutput::Offer),
            &chain::signer_utxo(&context, fixture.harvester)?,
            signer_script.clone(),
        );

        Ok(())
    })
}

/// The offer is created pending, with the terms of the witness and the creator and counterparty
/// in their roles.
#[simplex::test]
fn rejects_offer_with_other_storage(context: TestContext) -> anyhow::Result<()> {
    let fixture = Fixture::deploy(&context)?;
    let offer_parameters = fixture.account.get_parameters().offer_parameters;
    let network = *context.get_network();

    let term_edits: [fn(&mut OfferTerms); 5] = [
        |terms| terms.collateral_amount += 1,
        |terms| terms.principal_amount += 1,
        |terms| terms.offer_duration += 1,
        |terms| terms.interest_rate += 1,
        |terms| terms.liquidation_loan_to_value += 1,
    ];

    for offer_type in OfferType::ALL {
        let creation = fixture.creation(&context, offer_type)?;
        let storage = creation.offer.get_storage();

        let mut others = Vec::new();

        let mut other = storage;
        other.terms.offer_type = other_type(offer_type);
        others.push(other);

        let mut other = storage;
        (
            other.parties.lender_asset_id,
            other.parties.borrower_asset_id,
        ) = (
            storage.parties.borrower_asset_id,
            storage.parties.lender_asset_id,
        );
        others.push(other);

        let mut other = storage;
        other.state.is_active = true;
        others.push(other);

        for edit in term_edits {
            let mut other = storage;
            edit(&mut other.terms);
            others.push(other);
        }

        for other in others {
            let script = LendingOffer::new(
                offer_parameters,
                other,
                creation.offer.get_lending_offer_asset_id(),
                network,
            )
            .get_script_pubkey();

            let mut tx = creation.tx.clone();
            tamper::output(
                &mut tx,
                Creation::output(OfferCreationOutput::Offer),
                |output| output.script_pubkey = script,
            );

            rejects(&context, &tx);
        }
    }

    Ok(())
}

// Terms

/// The counterparty provides something on acceptance: the principal of a borrower offer and the
/// collateral of a lender offer.
#[simplex::test]
fn rejects_zero_requested_amount(context: TestContext) -> anyhow::Result<()> {
    let fixture = Fixture::deploy(&context)?;

    for offer_type in OfferType::ALL {
        let mut terms = terms(offer_type);
        match offer_type {
            OfferType::Borrower => terms.principal_amount = 0,
            OfferType::Lender => terms.collateral_amount = 0,
        }

        rejects(&context, &fixture.creation_unchecked(&context, terms)?.tx);
    }

    Ok(())
}

#[simplex::test]
fn rejects_zero_offer_duration(context: TestContext) -> anyhow::Result<()> {
    let fixture = Fixture::deploy(&context)?;

    for offer_type in OfferType::ALL {
        let terms = OfferTerms {
            offer_duration: 0,
            ..terms(offer_type)
        };

        rejects(&context, &fixture.creation_unchecked(&context, terms)?.tx);
    }

    Ok(())
}

#[simplex::test]
fn rejects_zero_liquidation_loan_to_value(context: TestContext) -> anyhow::Result<()> {
    let fixture = Fixture::deploy(&context)?;

    for offer_type in OfferType::ALL {
        let terms = OfferTerms {
            liquidation_loan_to_value: 0,
            ..terms(offer_type)
        };

        rejects(&context, &fixture.creation_unchecked(&context, terms)?.tx);
    }

    Ok(())
}

#[simplex::test]
fn rejects_too_long_offer_duration(context: TestContext) -> anyhow::Result<()> {
    let fixture = Fixture::deploy(&context)?;

    for offer_type in OfferType::ALL {
        let terms = OfferTerms {
            offer_duration: OfferTerms::MAX_OFFER_DURATION + 1,
            ..terms(offer_type)
        };

        rejects(&context, &fixture.creation_unchecked(&context, terms)?.tx);
    }

    Ok(())
}

/// The debt over the whole term fits in u64. Only a borrower offer requests a principal this
/// large, a lender offer would lock it.
#[simplex::test]
fn rejects_full_term_debt_overflow(context: TestContext) -> anyhow::Result<()> {
    let fixture = Fixture::deploy(&context)?;

    let terms = OfferTerms {
        principal_amount: u64::MAX - 10,
        ..terms(OfferType::Borrower)
    };

    rejects(&context, &fixture.creation_unchecked(&context, terms)?.tx);

    Ok(())
}

/// The account of a deployment with the same collateral and principal creates no offer.
#[simplex::test]
fn rejects_same_collateral_and_principal(context: TestContext) -> anyhow::Result<()> {
    let fixture = Fixture::deploy_with_same_assets(&context)?;

    for offer_type in OfferType::ALL {
        rejects(
            &context,
            &fixture.creation_unchecked(&context, terms(offer_type))?.tx,
        );
    }

    Ok(())
}

// Witness

/// The witness takes the path of the offer type and the terms of the offer.
#[simplex::test]
fn rejects_witness_of_other_offer(context: TestContext) -> anyhow::Result<()> {
    let fixture = Fixture::deploy(&context)?;

    let param_edits: [fn(&mut OfferCreationParamsTuple); 4] = [
        |params| params.0 += 1,
        |params| params.1 += 1,
        |params| params.2 += 1,
        |params| params.3 += 1,
    ];

    for offer_type in OfferType::ALL {
        let creation = fixture.creation(&context, offer_type)?;
        let path = LendingAccountWitnessBranch::from(&creation.terms)
            .build_witness()
            .path;

        let mut others = vec![path.flip()];

        for edit in param_edits {
            let mut other = path;
            match &mut other {
                Left(params) | Right(params) => edit(params),
            }
            others.push(other);
        }

        for other in others {
            let mut tx = creation.tx.clone();
            tamper::witness::<LendingAccountProgram>(&mut tx, Creation::ACCOUNT_INPUT, |witness| {
                witness.path = other
            });

            rejects(&context, &tx);
        }
    }

    Ok(())
}

// Metadata

/// The metadata output carries the contract ID, the offer type and the terms of the offer.
#[simplex::test]
fn rejects_metadata_of_other_offer(context: TestContext) -> anyhow::Result<()> {
    let fixture = Fixture::deploy(&context)?;
    let tapleaf_hash = LendingOffer::program(&fixture.account.get_parameters().offer_parameters)
        .get_tapleaf_hash();

    for offer_type in OfferType::ALL {
        let creation = fixture.creation(&context, offer_type)?;
        let metadata = OfferMetadata::new(tapleaf_hash, &creation.terms);

        let mut others = Vec::new();

        let mut other = metadata;
        other.contract_id[0] ^= 1;
        others.push(other);

        let mut other = metadata;
        other.offer_type = other_type(offer_type);
        others.push(other);

        for edit in [
            |other: &mut OfferMetadata| other.params.requested_amount += 1,
            |other: &mut OfferMetadata| other.params.offer_duration += 1,
            |other: &mut OfferMetadata| other.params.interest_rate += 1,
            |other: &mut OfferMetadata| other.params.liquidation_loan_to_value += 1,
        ] {
            let mut other = metadata;
            edit(&mut other);
            others.push(other);
        }

        for other in others {
            let mut tx = creation.tx.clone();
            tamper::output(
                &mut tx,
                Creation::output(OfferCreationOutput::Metadata),
                |output| output.script_pubkey = other.script(),
            );

            rejects(&context, &tx);
        }
    }

    Ok(())
}

/// The metadata is at its position of the layout.
#[simplex::test]
fn rejects_metadata_elsewhere(context: TestContext) -> anyhow::Result<()> {
    let fixture = Fixture::deploy(&context)?;
    let metadata = Creation::output(OfferCreationOutput::Metadata);

    // The change after the layout takes its place, with the metadata after it or gone
    rejects_after(&context, &fixture, |tx, _| {
        tamper::swap_outputs(tx, metadata, metadata + 1);

        Ok(())
    })?;

    rejects_after(&context, &fixture, |tx, _| {
        tx.remove_output(metadata);

        Ok(())
    })
}

// Fuzz

/// The values of one fuzz case: the account arguments of the template, and a witness that mostly
/// takes the path of `valid` and otherwise another path or other terms.
fn creation_values(
    arguments: LendingAccountArguments,
    valid: LendingAccountWitness,
) -> impl Strategy<Value = FuzzProgramValues> {
    let (is_left, params) = match valid.path {
        Left(params) => (true, params),
        Right(params) => (false, params),
    };
    let mostly = |expected: u64| prop_oneof![3 => Just(expected), 1 => any::<u64>()];

    (
        prop_oneof![3 => Just(is_left), 1 => any::<bool>()],
        (
            mostly(params.0),
            mostly(params.1),
            mostly(params.2),
            mostly(params.3),
        ),
    )
        .prop_map(move |(is_left, params)| FuzzProgramValues {
            arguments: arguments.clone().into(),
            witness: LendingAccountWitness {
                path: if is_left { Left(params) } else { Right(params) },
            }
            .into(),
            storage: Vec::new(),
        })
}

/// The account accepts the creation of an offer of `offer_type` exactly when the witness takes
/// the path and the terms of the offer.
fn fuzz_offer_creation(context: &TestContext<FuzzMode>, offer_type: OfferType) {
    let network = *context.get_network();
    let creation = fixture::fake_creation(network, offer_type);
    let valid = LendingAccountWitnessBranch::from(&creation.terms).build_witness();

    let mut scenario = Scenario::new(creation.tx);

    scenario
        .add::<LendingAccountProgram>("lending_account")
        .spends(Creation::ACCOUNT_INPUT)
        .custom_strategy(creation_values(fixture::fake_arguments(), valid.clone()));

    context
        .engine(scenario)
        .spec(move |case| {
            let account = case.program::<LendingAccountProgram>("lending_account");

            fuzz::accept_if(account.witness().path == valid.path)
        })
        .run();
}

#[simplex::fuzz]
fn fuzz_lending_account_create_borrower_offer(context: TestContext<FuzzMode>) {
    fuzz_offer_creation(&context, OfferType::Borrower);
}

#[simplex::fuzz]
fn fuzz_lending_account_create_lender_offer(context: TestContext<FuzzMode>) {
    fuzz_offer_creation(&context, OfferType::Lender);
}
