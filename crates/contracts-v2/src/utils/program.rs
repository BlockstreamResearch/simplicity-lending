use simplex::program::Program;
use simplex::simplicityhl::WitnessValues;
use simplex::transaction::{FinalTransaction, PartialInput, ProgramInput, UTXO};

/// The state of a contract that keeps it in a single storage slot: the value itself, or the hash
/// of the fields the witness reveals.
pub trait SingleSlotStorage {
    /// The value of the storage slot.
    fn slot(&self) -> [u8; 32];
}

/// `program` holding `storage`.
///
/// A clone of a program shares its compilation, so giving a clone new storage does not compile the
/// program again.
pub(crate) fn with_storage(mut program: Program, storage: &impl SingleSlotStorage) -> Program {
    program.set_storage([storage.slot()]);

    program
}

/// The program input that runs `program` with `witness`.
pub(crate) fn program_input(program: &Program, witness: impl Into<WitnessValues>) -> ProgramInput {
    ProgramInput::new(Box::new(program.clone()), witness)
}

/// Adds an input that spends `utxo` under `program` with `witness`.
pub(crate) fn attach_program_input(
    ft: &mut FinalTransaction,
    program: &Program,
    utxo: UTXO,
    witness: impl Into<WitnessValues>,
) {
    ft.add_program_input(
        PartialInput::new(utxo),
        program_input(program, witness),
        None,
    );
}
