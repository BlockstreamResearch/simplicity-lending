use simplex::fuzz::FuzzProgramTrait;
use simplex::simplicityhl::elements::Script;
use simplex::transaction::partial_input::IssuanceInput;
use simplex::transaction::{FinalTransaction, NativeSignature, PartialInput, PartialOutput, UTXO};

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

/// Edits what the input at `input` issues.
pub fn issuance(
    ft: &mut FinalTransaction,
    input: usize,
    edit: impl FnOnce(&mut Option<IssuanceInput>),
) {
    edit(&mut ft.inputs_mut()[input].issuance_input);
}

/// Puts the asset of the signer's `other` UTXO in output `output`, which must hold as much, and
/// moves what the output held to a new last output locked to `to`, keeping the transaction
/// balanced.
///
/// # Panics
/// Panics when `other` holds another amount than the output.
pub fn output_asset(ft: &mut FinalTransaction, output: usize, other: &UTXO, to: Script) {
    let edited = &mut ft.outputs_mut()[output];
    assert_eq!(
        edited.amount,
        other.explicit_amount(),
        "{other:?} holds as much as output {output}"
    );

    let (amount, asset) = (edited.amount, edited.asset);
    edited.asset = other.explicit_asset();

    ft.add_input(
        PartialInput::new(other.clone()),
        Some(NativeSignature::Ecdsa),
    );
    ft.add_output(PartialOutput::new(to, amount, asset));
}
