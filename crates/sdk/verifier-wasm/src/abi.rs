use std::sync::{Mutex, PoisonError};

use crate::address::program_address_json_answer;
use crate::amounts::intent_amounts_json;
use crate::guard_steps::{guard_steps_json, interface_key_json};
use crate::landed::landed_json_answer;
use crate::registry_interface::registry_interface_json;
use crate::relay::vector_relay_json_answer;
use crate::signing_review::signing_review_json;
use crate::stated_action::stated_action_json;
use crate::vector_signed_message::vector_signed_message_json;
use crate::vector_wallet::vector_wallet_json;
use crate::verification::step_json;
/// The input that JavaScript writes and the output that it reads. Both live in the module's memory,
/// so JavaScript reads them through a pointer.
static INPUT: Mutex<Vec<u8>> = Mutex::new(Vec::new());
static OUTPUT: Mutex<Vec<u8>> = Mutex::new(Vec::new());

/// Resizes the input to `len` bytes and returns where it starts. The pointer is valid until the
/// next call.
#[allow(unsafe_code, reason = "a WebAssembly export needs `#[no_mangle]`")]
#[no_mangle]
pub extern "C" fn input(len: usize) -> *mut u8 {
    let mut input = INPUT.lock().unwrap_or_else(PoisonError::into_inner);
    input.clear();
    input.resize(len, 0);

    input.as_mut_ptr()
}

/// Runs [`crate::step`] on the input, and returns the length of the JSON that [`output`] points at.
#[allow(unsafe_code, reason = "a WebAssembly export needs `#[no_mangle]`")]
#[no_mangle]
pub extern "C" fn verify() -> usize {
    let answer = step_json(&INPUT.lock().unwrap_or_else(PoisonError::into_inner)).to_string();
    write_output(answer)
}

/// Reads what a landed transaction reports for each intent, and returns the length of its JSON. The input of
/// this call is JSON, not the layout above.
#[allow(unsafe_code, reason = "a WebAssembly export needs `#[no_mangle]`")]
#[no_mangle]
pub extern "C" fn landed() -> usize {
    let answer = landed_json_answer(&INPUT.lock().unwrap_or_else(PoisonError::into_inner)).to_string();
    write_output(answer)
}

/// Derives a program address from its seeds, and returns the length of its JSON. The input of this
/// call is JSON, not the layout above.
#[allow(unsafe_code, reason = "a WebAssembly export needs `#[no_mangle]`")]
#[no_mangle]
pub extern "C" fn program_address() -> usize {
    let answer = program_address_json_answer(&INPUT.lock().unwrap_or_else(PoisonError::into_inner)).to_string();
    write_output(answer)
}

#[allow(unsafe_code, reason = "a WebAssembly export needs `#[no_mangle]`")]
#[no_mangle]
pub extern "C" fn signing_review() -> usize {
    let answer = signing_review_json(&INPUT.lock().unwrap_or_else(PoisonError::into_inner)).to_string();
    write_output(answer)
}

#[allow(unsafe_code, reason = "a WebAssembly export needs `#[no_mangle]`")]
#[no_mangle]
pub extern "C" fn registry_interface() -> usize {
    let answer = registry_interface_json(&INPUT.lock().unwrap_or_else(PoisonError::into_inner)).to_string();
    write_output(answer)
}

/// The interface key and the stated action of each intent of a request, which a scope guard's delay
/// and its schedules name.
/// The input has the layout above, and its message is JSON.
#[allow(unsafe_code, reason = "a WebAssembly export needs `#[no_mangle]`")]
#[no_mangle]
pub extern "C" fn guard_steps() -> usize {
    let answer = guard_steps_json(&INPUT.lock().unwrap_or_else(PoisonError::into_inner)).to_string();
    write_output(answer)
}

/// The scope key of an interface at a major version, which a timing rule of a guard names. The
/// input of this call is JSON, not the layout above.
#[allow(unsafe_code, reason = "a WebAssembly export needs `#[no_mangle]`")]
#[no_mangle]
pub extern "C" fn interface_key() -> usize {
    let answer = interface_key_json(&INPUT.lock().unwrap_or_else(PoisonError::into_inner)).to_string();
    write_output(answer)
}

/// The action that a schedule states, read back from the guard's counter as an intent. The input
/// has the layout above, and its message is JSON.
#[allow(unsafe_code, reason = "a WebAssembly export needs `#[no_mangle]`")]
#[no_mangle]
pub extern "C" fn stated_action() -> usize {
    let answer = stated_action_json(&INPUT.lock().unwrap_or_else(PoisonError::into_inner)).to_string();
    write_output(answer)
}

#[allow(unsafe_code, reason = "a WebAssembly export needs `#[no_mangle]`")]
#[no_mangle]
pub extern "C" fn intent_amounts() -> usize {
    let answer = intent_amounts_json(&INPUT.lock().unwrap_or_else(PoisonError::into_inner)).to_string();
    write_output(answer)
}

/// Reads a submitted Vector transaction before a generated key signs it, and returns the length of
/// its JSON. The input has the layout above.
#[allow(unsafe_code, reason = "a WebAssembly export needs `#[no_mangle]`")]
#[no_mangle]
pub extern "C" fn vector_relay() -> usize {
    let answer = vector_relay_json_answer(&INPUT.lock().unwrap_or_else(PoisonError::into_inner)).to_string();
    write_output(answer)
}

/// The form of the bytes that a Vector owner's wallet signed for a text, and returns the length of its
/// JSON. The input of this call is JSON, not the layout above.
#[allow(unsafe_code, reason = "a WebAssembly export needs `#[no_mangle]`")]
#[no_mangle]
pub extern "C" fn vector_signed_message() -> usize {
    let answer = vector_signed_message_json(&INPUT.lock().unwrap_or_else(PoisonError::into_inner)).to_string();
    write_output(answer)
}

/// Reads the identity that a Vector account stores, and returns the length of its JSON. The input of
/// this call is JSON, not the layout above.
#[allow(unsafe_code, reason = "a WebAssembly export needs `#[no_mangle]`")]
#[no_mangle]
pub extern "C" fn vector_wallet() -> usize {
    let answer = vector_wallet_json(&INPUT.lock().unwrap_or_else(PoisonError::into_inner)).to_string();
    write_output(answer)
}

#[allow(unsafe_code, reason = "a WebAssembly export needs `#[no_mangle]`")]
#[no_mangle]
pub extern "C" fn output() -> *const u8 {
    OUTPUT.lock().unwrap_or_else(PoisonError::into_inner).as_ptr()
}

fn write_output(answer: String) -> usize {
    let mut output = OUTPUT.lock().unwrap_or_else(PoisonError::into_inner);
    *output = answer.into_bytes();
    output.len()
}
