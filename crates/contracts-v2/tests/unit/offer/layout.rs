use lending_contracts_v2::artifacts::tests::offer::layout::LayoutProgram;
use lending_contracts_v2::artifacts::tests::offer::layout::derived_layout::{
    LayoutArguments, LayoutWitness,
};
use lending_contracts_v2::lending_offer::layout::{
    AcceptInput, BorrowerOfferAcceptOutput, CancelInput, CancelOutput, FinalRepaymentInput,
    FinalRepaymentOutput, LenderLiquidationInput, LenderLiquidationOutput, LenderOfferAcceptOutput,
    PartialRepaymentInput, PartialRepaymentOutput, ThirdPartyLiquidationInput,
    ThirdPartyLiquidationOutput,
};

use crate::support::case::DispatchCase;
use crate::support::expect::Rejection::Assertion;

/// The functions of the test program, the layout functions of the offer spending paths.
#[derive(Clone, Copy, Debug)]
enum Function {
    AcceptInputs = 0,
    AcceptOutputs = 1,
    BorrowerOfferAcceptOutputs = 2,
    LenderOfferAcceptOutputs = 3,
    CancelInputs = 4,
    CancelOutputs = 5,
    LenderLiquidationInputs = 6,
    LenderLiquidationOutputs = 7,
    ThirdPartyLiquidationInputs = 8,
    ThirdPartyLiquidationOutputs = 9,
    PartialRepaymentInputs = 10,
    PartialRepaymentOutputs = 11,
    FinalRepaymentInputs = 12,
    FinalRepaymentOutputs = 13,
}

const FUNCTIONS: u8 = 14;

/// Every layout function with the positions the SDK places its elements at, in the order of the
/// tuple it returns. The accept outputs shared by both offer types are checked against the
/// positions of each type.
fn sdk_layouts() -> Vec<(Function, Vec<u32>)> {
    use Function::*;

    vec![
        (
            AcceptInputs,
            positions([
                AcceptInput::Offer.index(),
                AcceptInput::CounterpartyNft.index(),
                AcceptInput::LockedAsset.index(),
                AcceptInput::Tick.index(),
                AcceptInput::Verifier.index(),
            ]),
        ),
        (
            AcceptOutputs,
            positions([
                BorrowerOfferAcceptOutput::CounterpartyNft.index(),
                BorrowerOfferAcceptOutput::Offer.index(),
                BorrowerOfferAcceptOutput::Collateral.index(),
            ]),
        ),
        (
            AcceptOutputs,
            positions([
                LenderOfferAcceptOutput::CounterpartyNft.index(),
                LenderOfferAcceptOutput::Offer.index(),
                LenderOfferAcceptOutput::Collateral.index(),
            ]),
        ),
        (
            BorrowerOfferAcceptOutputs,
            positions([
                BorrowerOfferAcceptOutput::BorrowerPrincipal.index(),
                BorrowerOfferAcceptOutput::Tick.index(),
                BorrowerOfferAcceptOutput::Verifier.index(),
            ]),
        ),
        (
            LenderOfferAcceptOutputs,
            positions([
                LenderOfferAcceptOutput::Tick.index(),
                LenderOfferAcceptOutput::Verifier.index(),
            ]),
        ),
        (
            CancelInputs,
            positions([
                CancelInput::CreatorNft.index(),
                CancelInput::Offer.index(),
                CancelInput::CounterpartyNft.index(),
                CancelInput::LockedAsset.index(),
            ]),
        ),
        (
            CancelOutputs,
            positions([
                CancelOutput::Offer.index(),
                CancelOutput::CreatorNft.index(),
                CancelOutput::CounterpartyNft.index(),
            ]),
        ),
        (
            LenderLiquidationInputs,
            positions([
                LenderLiquidationInput::LenderNft.index(),
                LenderLiquidationInput::Offer.index(),
                LenderLiquidationInput::Collateral.index(),
                LenderLiquidationInput::Tick.index(),
                LenderLiquidationInput::Vault.index(),
            ]),
        ),
        (
            LenderLiquidationOutputs,
            positions([
                LenderLiquidationOutput::LenderNft.index(),
                LenderLiquidationOutput::Offer.index(),
                LenderLiquidationOutput::Tick.index(),
            ]),
        ),
        (
            ThirdPartyLiquidationInputs,
            positions([
                ThirdPartyLiquidationInput::Offer.index(),
                ThirdPartyLiquidationInput::Collateral.index(),
                ThirdPartyLiquidationInput::Tick.index(),
                ThirdPartyLiquidationInput::Verifier.index(),
                ThirdPartyLiquidationInput::Vault.index(),
            ]),
        ),
        (
            ThirdPartyLiquidationOutputs,
            positions([
                ThirdPartyLiquidationOutput::Offer.index(),
                ThirdPartyLiquidationOutput::Tick.index(),
                ThirdPartyLiquidationOutput::Verifier.index(),
                ThirdPartyLiquidationOutput::Vault.index(),
                ThirdPartyLiquidationOutput::ProtocolCollateral.index(),
            ]),
        ),
        (
            PartialRepaymentInputs,
            positions([
                PartialRepaymentInput::BorrowerNft.index(),
                PartialRepaymentInput::Offer.index(),
                PartialRepaymentInput::Collateral.index(),
                PartialRepaymentInput::Tick.index(),
                PartialRepaymentInput::Verifier.index(),
                PartialRepaymentInput::Vault.index(),
            ]),
        ),
        (
            PartialRepaymentOutputs,
            positions([
                PartialRepaymentOutput::BorrowerNft.index(),
                PartialRepaymentOutput::Offer.index(),
                PartialRepaymentOutput::Collateral.index(),
                PartialRepaymentOutput::Tick.index(),
                PartialRepaymentOutput::Verifier.index(),
                PartialRepaymentOutput::Vault.index(),
            ]),
        ),
        (
            FinalRepaymentInputs,
            positions([
                FinalRepaymentInput::BorrowerNft.index(),
                FinalRepaymentInput::Offer.index(),
                FinalRepaymentInput::Collateral.index(),
                FinalRepaymentInput::Tick.index(),
                FinalRepaymentInput::Vault.index(),
            ]),
        ),
        (
            FinalRepaymentOutputs,
            positions([
                FinalRepaymentOutput::BorrowerNft.index(),
                FinalRepaymentOutput::Offer.index(),
                FinalRepaymentOutput::Tick.index(),
                FinalRepaymentOutput::Vault.index(),
            ]),
        ),
    ]
}

fn positions<const N: usize>(positions: [u32; N]) -> Vec<u32> {
    positions.to_vec()
}

/// The program accepts when the layout function returns the claimed positions.
#[derive(Clone, Debug)]
struct Case {
    witness: LayoutWitness,
}

impl Case {
    /// Claims `positions` for `function`. They go to the witness field of their size, the one the
    /// function is compared with.
    fn new(function: Function, positions: &[u32]) -> Self {
        let mut witness = LayoutWitness {
            function_index: function as u8,
            layout_2: (0, 0),
            layout_3: (0, 0, 0),
            layout_4: (0, 0, 0, 0),
            layout_5: (0, 0, 0, 0, 0),
            layout_6: (0, 0, 0, 0, 0, 0),
        };

        match *positions {
            [a, b] => witness.layout_2 = (a, b),
            [a, b, c] => witness.layout_3 = (a, b, c),
            [a, b, c, d] => witness.layout_4 = (a, b, c, d),
            [a, b, c, d, e] => witness.layout_5 = (a, b, c, d, e),
            [a, b, c, d, e, f] => witness.layout_6 = (a, b, c, d, e, f),
            _ => panic!("no layout of {} positions", positions.len()),
        }

        Self { witness }
    }

    /// The same case under an index that selects no function.
    fn unknown_function(mut self) -> Self {
        self.witness.function_index = FUNCTIONS;
        self
    }
}

impl DispatchCase for Case {
    type Program = LayoutProgram;

    fn program(&self) -> LayoutProgram {
        LayoutProgram::new(LayoutArguments::default())
    }

    fn witness(&self) -> LayoutWitness {
        self.witness.clone()
    }
}

#[test]
fn rejects_unknown_function() {
    let (function, positions) = &sdk_layouts()[0];

    Case::new(*function, positions)
        .unknown_function()
        .rejects(Assertion);
}

#[test]
fn layouts_match_sdk() {
    for (function, positions) in sdk_layouts() {
        Case::new(function, &positions).accepts();
    }
}

#[test]
fn rejects_shifted_position() {
    for (function, positions) in sdk_layouts() {
        for element in 0..positions.len() {
            let mut claimed = positions.clone();
            claimed[element] += 1;

            Case::new(function, &claimed).rejects(Assertion);
        }
    }
}

#[test]
fn rejects_swapped_positions() {
    for (function, positions) in sdk_layouts() {
        for element in 1..positions.len() {
            let mut claimed = positions.clone();
            claimed.swap(element - 1, element);

            Case::new(function, &claimed).rejects(Assertion);
        }
    }
}
