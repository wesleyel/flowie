//! Ask Android for this application's accepted system issuers when a session starts.
//! Keep a reference to the process-wide Application, never an Activity or a JNIEnv.
use std::sync::OnceLock;

use jni::objects::{GlobalRef, JByteArray, JObject, JObjectArray};
use jni::{JNIEnv, JavaVM};

static APPLICATION: OnceLock<(JavaVM, GlobalRef)> = OnceLock::new();

// SAFETY: the package's only definition of FlowieApplication.bindSystemTrust()V.
#[unsafe(no_mangle)]
pub extern "system" fn Java_org_flowie_rune_FlowieApplication_bindSystemTrust(env: JNIEnv<'_>, app: JObject<'_>) {
    if let (Ok(vm), Ok(app)) = (env.get_java_vm(), env.new_global_ref(app)) {
        let _ = APPLICATION.set((vm, app));
    } else {
        let _ = env.exception_clear();
    }
}

pub(super) fn issuers() -> Option<Vec<Vec<u8>>> {
    let (vm, app) = APPLICATION.get()?;
    let mut env = vm.attach_current_thread().ok()?;
    let result = env.with_local_frame(8, |env| read_issuers(env, app));
    if result.is_err() {
        // Fail closed without unwinding into Java or logging the exception's contents.
        let _ = env.exception_clear();
    }
    result.ok()
}

fn read_issuers(env: &mut JNIEnv<'_>, app: &GlobalRef) -> jni::errors::Result<Vec<Vec<u8>>> {
    let raw = env.call_method(app.as_obj(), "syncSystemRoots", "()[[B", &[])?.l()?;
    let array = JObjectArray::from(raw);
    let mut result = Vec::new();
    for index in 0..env.get_array_length(&array)? {
        let der = JByteArray::from(env.get_object_array_element(&array, index)?);
        result.push(env.convert_byte_array(&der)?);
        env.delete_local_ref(der)?;
    }
    Ok(result)
}
