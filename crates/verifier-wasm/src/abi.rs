use std::sync::{Mutex, PoisonError};

use crate::address::program_address_json_answer;
use crate::amounts::intent_amounts_json;
use crate::bunker::{bunker_json_answer, owned_bunkers_json_answer, owner_messages_json_answer};
use crate::landed::landed_json_answer;
use crate::owner_review::owner_review_json;
use crate::owner_signature::owner_signature_json;
use crate::registry_interface::registry_interface_json;
use crate::relay::relay_json_answer;
use crate::signed_message::signed_message_json;
use crate::signing_review::signing_review_json;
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

/// Derives a bunker's addresses from its create key, or a vault's from its bunker and index, and
/// returns the length of its JSON. The input of this call is JSON, not the layout above.
#[allow(unsafe_code, reason = "a WebAssembly export needs `#[no_mangle]`")]
#[no_mangle]
pub extern "C" fn bunker() -> usize {
    let answer = bunker_json_answer(&INPUT.lock().unwrap_or_else(PoisonError::into_inner)).to_string();
    write_output(answer)
}

/// The bunkers that an owner's key account lists and that still name the owner, and returns the
/// length of its JSON.
#[allow(unsafe_code, reason = "a WebAssembly export needs `#[no_mangle]`")]
#[no_mangle]
pub extern "C" fn owned_bunkers() -> usize {
    let answer = owned_bunkers_json_answer(&INPUT.lock().unwrap_or_else(PoisonError::into_inner)).to_string();
    write_output(answer)
}

/// The bytes that a bunker's owner signs, and returns the length of their JSON. The input of this
/// call is JSON, not the layout above.
#[allow(unsafe_code, reason = "a WebAssembly export needs `#[no_mangle]`")]
#[no_mangle]
pub extern "C" fn owner_messages() -> usize {
    let answer = owner_messages_json_answer(&INPUT.lock().unwrap_or_else(PoisonError::into_inner)).to_string();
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
pub extern "C" fn bunker_relay() -> usize {
    let answer = relay_json_answer(&INPUT.lock().unwrap_or_else(PoisonError::into_inner)).to_string();
    write_output(answer)
}

#[allow(unsafe_code, reason = "a WebAssembly export needs `#[no_mangle]`")]
#[no_mangle]
pub extern "C" fn owner_review() -> usize {
    let answer = owner_review_json(&INPUT.lock().unwrap_or_else(PoisonError::into_inner)).to_string();
    write_output(answer)
}

/// The form of the bytes that an owner's wallet signed for a text. The input of this call is JSON.
#[allow(unsafe_code, reason = "a WebAssembly export needs `#[no_mangle]`")]
#[no_mangle]
pub extern "C" fn signed_message() -> usize {
    let answer = signed_message_json(&INPUT.lock().unwrap_or_else(PoisonError::into_inner)).to_string();
    write_output(answer)
}

/// Checks an owner's signature with the scheme of its kind. The input of this call is JSON.
#[allow(unsafe_code, reason = "a WebAssembly export needs `#[no_mangle]`")]
#[no_mangle]
pub extern "C" fn owner_signature() -> usize {
    let answer = owner_signature_json(&INPUT.lock().unwrap_or_else(PoisonError::into_inner)).to_string();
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

#[allow(unsafe_code, reason = "a WebAssembly export needs `#[no_mangle]`")]
#[no_mangle]
pub extern "C" fn intent_amounts() -> usize {
    let answer = intent_amounts_json(&INPUT.lock().unwrap_or_else(PoisonError::into_inner)).to_string();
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
