//! Generic-password items in the login Keychain.

use security_framework::passwords::{
    delete_generic_password, get_generic_password, set_generic_password,
};

const ERR_SEC_ITEM_NOT_FOUND: i32 = -25300;

pub fn get(service: &str, account: &str) -> Result<Option<String>, String> {
    match get_generic_password(service, account) {
        Ok(bytes) => Ok(Some(String::from_utf8_lossy(&bytes).into_owned())),
        Err(e) if e.code() == ERR_SEC_ITEM_NOT_FOUND => Ok(None),
        Err(e) => Err(format!("keychain read failed: {e}")),
    }
}

pub fn set(service: &str, account: &str, value: &str) -> Result<(), String> {
    set_generic_password(service, account, value.as_bytes())
        .map_err(|e| format!("keychain write failed: {e}"))
}

pub fn delete(service: &str, account: &str) -> Result<(), String> {
    match delete_generic_password(service, account) {
        Ok(()) => Ok(()),
        Err(e) if e.code() == ERR_SEC_ITEM_NOT_FOUND => Ok(()),
        Err(e) => Err(format!("keychain delete failed: {e}")),
    }
}
