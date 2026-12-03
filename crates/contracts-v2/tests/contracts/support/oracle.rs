use simplex::TestContext;
use simplex::simplicityhl::elements::secp256k1_zkp::{Keypair, Message, Secp256k1, XOnlyPublicKey};
use simplex::simplicityhl::elements::{AssetId, Script};
use simplex::transaction::{
    FinalTransaction, NativeSignature, PartialInput, PartialOutput, ProgramInput, UTXO,
};

use lending_contracts_v2::artifacts::tests::support::verifier_stub::VerifierStubProgram;
use lending_contracts_v2::artifacts::tests::support::verifier_stub::derived_verifier_stub::{
    VerifierStubArguments, VerifierStubWitness,
};
use lending_contracts_v2::lending_offer::PriceWitness;
use lending_contracts_v2::price_oracle::{PriceFeedData, SignedPrice};

use crate::support::chain;

/// The Tick asset the oracle issues, enough for many Ticks.
const TICK_SUPPLY: u64 = 1_000_000_000_000_000;
/// The Verifier asset the oracle issues, one unit per Verifier.
const VERIFIER_SUPPLY: u64 = 1_000;

/// The price feed the fixtures quote the collateral on.
pub const PRICE_FEED_ID: u32 = 7;

/// A stand-in for the oracle network on the test chain: it issues the Tick and the Verifier assets
/// to the default signer, signs prices with its own key, and locks Verifiers to that key.
///
/// A consumer checks only that the Verifier is locked to the signer with the tapleaf hash the price
/// witness names, so a stub program takes the place of the real one.
pub struct Oracle {
    keypair: Keypair,
    tick_asset: AssetId,
    verifier_asset: AssetId,
}

impl Oracle {
    /// Issues the Tick and the Verifier assets.
    pub fn deploy(context: &TestContext) -> anyhow::Result<Self> {
        Ok(Self {
            keypair: keypair(0x0a),
            tick_asset: chain::issue_asset(context, TICK_SUPPLY)?,
            verifier_asset: chain::issue_asset(context, VERIFIER_SUPPLY)?,
        })
    }

    pub fn tick_asset(&self) -> AssetId {
        self.tick_asset
    }

    pub fn verifier_asset(&self) -> AssetId {
        self.verifier_asset
    }

    /// The key the oracle signs prices with and locks Verifiers to.
    pub fn key(&self) -> &Keypair {
        &self.keypair
    }

    /// A Tick of the default signer that tells `time`.
    pub fn tick(&self, context: &TestContext, time: u64) -> anyhow::Result<UTXO> {
        let supply = chain::largest_signer_utxo(context, self.tick_asset)?;
        let change = supply
            .explicit_amount()
            .checked_sub(time)
            .ok_or_else(|| anyhow::anyhow!("the oracle has Ticks left"))?;
        let script = chain::signer_script(context);

        let mut ft = FinalTransaction::new();
        ft.add_input(PartialInput::new(supply), Some(NativeSignature::Ecdsa));
        ft.add_output(PartialOutput::new(script.clone(), time, self.tick_asset));
        ft.add_output(PartialOutput::new(script.clone(), change, self.tick_asset));

        chain::created(context, &ft, &script, |utxo| {
            utxo.explicit_asset() == self.tick_asset && utxo.explicit_amount() == time
        })
    }

    /// A Verifier locked to the oracle key.
    pub fn verifier(&self, context: &TestContext) -> anyhow::Result<UTXO> {
        let supply = chain::largest_signer_utxo(context, self.verifier_asset)?;
        let change = supply.explicit_amount() - 1;
        let script = self.verifier_script(context);

        let mut ft = FinalTransaction::new();
        ft.add_input(PartialInput::new(supply), Some(NativeSignature::Ecdsa));
        ft.add_output(PartialOutput::new(script.clone(), 1, self.verifier_asset));

        if change > 0 {
            ft.add_output(PartialOutput::new(
                chain::signer_script(context),
                change,
                self.verifier_asset,
            ));
        }

        chain::create(context, &ft, &script)
    }

    /// Spends `verifier` in `ft`.
    pub fn attach_verifier(&self, ft: &mut FinalTransaction, verifier: UTXO) {
        ft.add_program_input(
            PartialInput::new(verifier),
            ProgramInput::new(
                Box::new(self.stub().as_ref().clone()),
                VerifierStubWitness {},
            ),
            None,
        );
    }

    /// `price` of the collateral with `decimals`, signed by the oracle and valid until
    /// `valid_until`.
    pub fn price(&self, price: u64, decimals: u32, valid_until: u64) -> PriceWitness {
        self.signed(&self.keypair, PRICE_FEED_ID, price, decimals, valid_until)
    }

    /// Like [`Self::price`], but with the feed, the signing key or both chosen by the test.
    pub fn signed(
        &self,
        signer: &Keypair,
        feed_id: u32,
        price: u64,
        decimals: u32,
        valid_until: u64,
    ) -> PriceWitness {
        let data = PriceFeedData {
            feed_id,
            price,
            decimals,
            received_at: 0,
            valid_until,
        };
        let message = Message::from_digest(SignedPrice::message_for(&data));
        let signature = Secp256k1::new().sign_schnorr_no_aux_rand(&message, signer);

        PriceWitness {
            signed_price: SignedPrice::new(data, x_only(signer).serialize(), *signature.as_ref()),
            verifier_tapleaf_hash: self.stub().get_tapleaf_hash(),
        }
    }

    /// The Verifier program, locked to the oracle key.
    fn stub(&self) -> VerifierStubProgram {
        VerifierStubProgram::new(VerifierStubArguments::default())
            .with_taproot_pubkey(x_only(&self.keypair))
    }

    fn verifier_script(&self, context: &TestContext) -> Script {
        self.stub().get_script_pubkey(context.get_network())
    }
}

/// A key other than the oracle's, distinct per `tag`.
pub fn other_key(tag: u8) -> Keypair {
    keypair(tag)
}

fn keypair(tag: u8) -> Keypair {
    Keypair::from_seckey_slice(&Secp256k1::new(), &[tag; 32]).expect("a valid secret key")
}

fn x_only(keypair: &Keypair) -> XOnlyPublicKey {
    keypair.x_only_public_key().0
}
