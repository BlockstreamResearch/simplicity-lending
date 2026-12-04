use simplex::fuzz::FuzzProgramTrait;
use simplex::simplicityhl::elements::Script;
use simplex::transaction::{FinalTransaction, PartialInput, PartialOutput, UTXO};

/// Edits the witness of the `P` spending `input`.
///
/// # Panics
/// Panics when `input` is not spent by a `P`.
pub fn witness<P: FuzzProgramTrait>(
    ft: &mut FinalTransaction,
    input: usize,
    edit: impl FnOnce(&mut P::Witness),
) {
    let program_input = ft.inputs_mut()[input]
        .program_input
        .as_mut()
        .unwrap_or_else(|| panic!("input {input} runs no program"));

    let mut witness = P::Witness::try_from(&program_input.witness)
        .unwrap_or_else(|error| panic!("input {input} has another program's witness: {error}"));
    edit(&mut witness);

    program_input.witness = witness.into();
}

/// Swaps inputs `a` and `b`, witnesses included.
pub fn swap_inputs(ft: &mut FinalTransaction, a: usize, b: usize) {
    ft.inputs_mut().swap(a, b);
}

/// Spends `utxo` at `input` in place of the UTXO it spent, keeping how the input is signed.
pub fn input_utxo(ft: &mut FinalTransaction, input: usize, utxo: UTXO) {
    ft.inputs_mut()[input].partial_input = PartialInput::new(utxo);
}

/// Edits the output at `output`.
pub fn output(ft: &mut FinalTransaction, output: usize, edit: impl FnOnce(&mut PartialOutput)) {
    edit(&mut ft.outputs_mut()[output]);
}

/// Swaps outputs `a` and `b`.
pub fn swap_outputs(ft: &mut FinalTransaction, a: usize, b: usize) {
    ft.outputs_mut().swap(a, b);
}

/// Moves 1 of what output `output` holds to a new last output locked to `to`, keeping the
/// transaction balanced.
pub fn shorten_output(ft: &mut FinalTransaction, output: usize, to: Script) {
    let edited = &mut ft.outputs_mut()[output];
    edited.amount -= 1;
    let asset = edited.asset;

    ft.add_output(PartialOutput::new(to, 1, asset));
}
