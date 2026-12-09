use lending_contracts_v2::artifacts::tests::account::layout::LayoutProgram;
use lending_contracts_v2::artifacts::tests::account::layout::derived_layout::{
    LayoutArguments, LayoutWitness,
};
use lending_contracts_v2::lending_account::layout::{OfferCreationInput, OfferCreationOutput};

use crate::support::case::DispatchCase;
use crate::support::expect::Rejection::Assertion;

/// The functions of the test program, the layout functions of the account spending path.
#[derive(Clone, Copy, Debug)]
enum Function {
    OfferCreationInputs = 0,
    OfferCreationOutputs = 1,
}

const FUNCTIONS: u8 = 2;

/// Every layout function with the positions the SDK places its elements at, in the order of the
/// tuple it returns.
fn sdk_layouts() -> Vec<(Function, Vec<u32>)> {
    use Function::*;

    vec![
        (
            OfferCreationInputs,
            vec![
                OfferCreationInput::AccountAuth.index(),
                OfferCreationInput::LendingAccount.index(),
                OfferCreationInput::Funding.index(),
            ],
        ),
        (
            OfferCreationOutputs,
            vec![
                OfferCreationOutput::AccountAuth.index(),
                OfferCreationOutput::LendingAccount.index(),
                OfferCreationOutput::CreatorNft.index(),
                OfferCreationOutput::CounterpartyNft.index(),
                OfferCreationOutput::LockedAsset.index(),
                OfferCreationOutput::Offer.index(),
                OfferCreationOutput::Metadata.index(),
            ],
        ),
    ]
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
            layout_3: (0, 0, 0),
            layout_7: (0, 0, 0, 0, 0, 0, 0),
        };

        match *positions {
            [a, b, c] => witness.layout_3 = (a, b, c),
            [a, b, c, d, e, f, g] => witness.layout_7 = (a, b, c, d, e, f, g),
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
