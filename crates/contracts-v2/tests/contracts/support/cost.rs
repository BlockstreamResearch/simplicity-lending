use std::fmt;

use simplex::TestContext;
use simplex::simplicityhl::elements::encode;
use simplex::simplicityhl::simplicity::bitcoin::Weight;
use simplex::simplicityhl::simplicity::jet::Elements;
use simplex::simplicityhl::simplicity::{BitIter, RedeemNode};
use simplex::transaction::FinalTransaction;

use crate::support::chain;

/// What the program at one input of a transaction costs to run and what its witness stack pays
/// for: consensus accepts the input while the cost stays within the budget.
#[derive(Debug, Clone, Copy)]
pub struct InputCost {
    /// The static cost of the pruned program, in weight units.
    pub cost_wu: u64,
    /// The serialized witness stack plus the 50 free weight units.
    pub budget_wu: u64,
    pub program_bytes: usize,
    pub witness_bytes: usize,
}

impl fmt::Display for InputCost {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "cost {} of {} WU ({}%), program {} B, witness {} B",
            self.cost_wu,
            self.budget_wu,
            self.cost_wu * 100 / self.budget_wu,
            self.program_bytes,
            self.witness_bytes
        )
    }
}

/// The cost of the program `ft` runs at `input`, as the signer finalizes it.
pub fn of_input(
    context: &TestContext,
    ft: &FinalTransaction,
    input: usize,
) -> anyhow::Result<InputCost> {
    let (tx, _) = context
        .get_default_signer()
        .finalize(&chain::with_explicit_change(context, ft))?;

    // A Simplicity spend carries the witness, the program, the script and the control block
    let stack = tx.input[input].witness.script_witness.to_vec();
    let [witness, program, ..] = stack.as_slice() else {
        anyhow::bail!("input {input} is not a Simplicity spend");
    };

    let redeem = RedeemNode::decode::<_, _, Elements>(
        BitIter::from(program.iter().copied()),
        BitIter::from(witness.iter().copied()),
    )?;

    Ok(InputCost {
        cost_wu: Weight::from(redeem.bounds().cost).to_wu(),
        budget_wu: encode::serialize(&stack).len() as u64 + 50,
        program_bytes: program.len(),
        witness_bytes: witness.len(),
    })
}
