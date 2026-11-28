use jni::objects::{GlobalRef, JString, JValue};
use jni::{JNIEnv, JavaVM};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

static JVM: OnceLock<JavaVM> = OnceLock::new();
static ADAPTERS_CLASS: OnceLock<GlobalRef> = OnceLock::new();

#[derive(Default)]
struct FallbackStore {
    next_db_id: i32,
    dbs: HashMap<i32, Vec<serde_json::Value>>,
    keytar: HashMap<(String, String), String>,
}

static FALLBACK: OnceLock<Mutex<FallbackStore>> = OnceLock::new();

fn fallback() -> &'static Mutex<FallbackStore> {
    FALLBACK.get_or_init(|| Mutex::new(FallbackStore::default()))
}

/// Capture the JVM and `NativeAdapters` class reference from a Java-attached JNI thread
/// so Rust background threads (`electron-main-rs`) can invoke Android SQLite, Keystore, and SAF dialogs safely.
pub fn init_jni_adapters(env: &mut JNIEnv) {
    if JVM.get().is_none() {
        if let Ok(vm) = env.get_java_vm() {
            let _ = JVM.set(vm);
        }
    }
    if ADAPTERS_CLASS.get().is_none() {
        if let Ok(cls) = env.find_class("dev/electron2apk/runtime/NativeAdapters") {
            if let Ok(gref) = env.new_global_ref(cls) {
                let _ = ADAPTERS_CLASS.set(gref);
            }
        }
    }
}

fn with_jni<R>(
    f: impl FnOnce(&mut JNIEnv, &jni::objects::JClass) -> Result<R, String>,
) -> Option<Result<R, String>> {
    let vm = JVM.get()?;
    let cls_ref = ADAPTERS_CLASS.get()?;
    let mut env = match vm.attach_current_thread() {
        Ok(e) => e,
        Err(e) => return Some(Err(format!("JNI attach error: {e}"))),
    };
    let cls_obj = cls_ref.as_obj();
    let jcls: &jni::objects::JClass = cls_obj.into();
    Some(f(&mut env, jcls))
}

fn take_jstring(env: &mut JNIEnv, val: jni::objects::JValueOwned) -> Result<String, String> {
    let obj = val.l().map_err(|e| format!("JNI return type error: {e}"))?;
    if obj.is_null() {
        return Ok(String::new());
    }
    let jstr = JString::from(obj);
    let s = env
        .get_string(&jstr)
        .map_err(|e| format!("JNI get_string error: {e}"))?
        .to_string_lossy()
        .into_owned();
    Ok(s)
}

#[cfg(feature = "sqlite")]
pub fn sqlite_open(db_path: &str) -> Result<i32, String> {
    if let Some(res) = with_jni(|env, cls| {
        let jpath = env.new_string(db_path).map_err(|e| e.to_string())?;
        let out = env
            .call_static_method(
                cls,
                "sqliteOpen",
                "(Ljava/lang/String;)I",
                &[JValue::Object(&jpath)],
            )
            .map_err(|e| format!("NativeAdapters.sqliteOpen failed: {e}"))?;
        out.i().map_err(|e| e.to_string())
    }) {
        return res;
    }

    let mut st = fallback().lock().map_err(|_| "lock poisoned".to_string())?;
    st.next_db_id += 1;
    let id = st.next_db_id;
    st.dbs.insert(id, Vec::new());
    Ok(id)
}

#[cfg(not(feature = "sqlite"))]
pub fn sqlite_open(_db_path: &str) -> Result<i32, String> {
    Err("Feature 'sqlite' was stripped at compile time via --specialize".into())
}

#[cfg(feature = "sqlite")]
pub fn sqlite_exec(db_id: i32, sql: &str) -> Result<(), String> {
    if let Some(res) = with_jni(|env, cls| {
        let jsql = env.new_string(sql).map_err(|e| e.to_string())?;
        let out = env
            .call_static_method(
                cls,
                "sqliteExec",
                "(ILjava/lang/String;)Ljava/lang/String;",
                &[JValue::Int(db_id), JValue::Object(&jsql)],
            )
            .map_err(|e| format!("NativeAdapters.sqliteExec failed: {e}"))?;
        let json_str = take_jstring(env, out)?;
        let v: serde_json::Value = serde_json::from_str(&json_str).map_err(|e| e.to_string())?;
        if v.get("ok").and_then(|b| b.as_bool()).unwrap_or(false) {
            Ok(())
        } else {
            Err(v
                .get("error")
                .and_then(|s| s.as_str())
                .unwrap_or("sqliteExec error")
                .to_string())
        }
    }) {
        return res;
    }

    let st = fallback().lock().map_err(|_| "lock poisoned".to_string())?;
    if !st.dbs.contains_key(&db_id) {
        return Err(format!("Unknown sqlite db_id {db_id}"));
    }
    Ok(())
}

#[cfg(not(feature = "sqlite"))]
pub fn sqlite_exec(_db_id: i32, _sql: &str) -> Result<(), String> {
    Err("Feature 'sqlite' was stripped at compile time via --specialize".into())
}

#[cfg(feature = "sqlite")]
pub fn sqlite_run(db_id: i32, sql: &str, params_json: &str) -> Result<String, String> {
    if let Some(res) = with_jni(|env, cls| {
        let jsql = env.new_string(sql).map_err(|e| e.to_string())?;
        let jparams = env.new_string(params_json).map_err(|e| e.to_string())?;
        let out = env
            .call_static_method(
                cls,
                "sqliteRun",
                "(ILjava/lang/String;Ljava/lang/String;)Ljava/lang/String;",
                &[JValue::Int(db_id), JValue::Object(&jsql), JValue::Object(&jparams)],
            )
            .map_err(|e| format!("NativeAdapters.sqliteRun failed: {e}"))?;
        take_jstring(env, out)
    }) {
        return res;
    }

    let mut st = fallback().lock().map_err(|_| "lock poisoned".to_string())?;
    let rows = st
        .dbs
        .get_mut(&db_id)
        .ok_or_else(|| format!("Unknown db_id {db_id}"))?;
    let params: Vec<serde_json::Value> = serde_json::from_str(params_json).unwrap_or_default();
    if sql.trim_start().to_ascii_uppercase().starts_with("INSERT") {
        let id = rows.len() as i64 + 1;
        rows.push(serde_json::json!({ "id": id, "params": params }));
        Ok(serde_json::json!({ "ok": true, "changes": 1, "lastInsertRowid": id }).to_string())
    } else {
        Ok(serde_json::json!({ "ok": true, "changes": 1, "lastInsertRowid": 0 }).to_string())
    }
}

#[cfg(not(feature = "sqlite"))]
pub fn sqlite_run(_db_id: i32, _sql: &str, _params_json: &str) -> Result<String, String> {
    Err("Feature 'sqlite' was stripped at compile time via --specialize".into())
}

#[cfg(feature = "sqlite")]
pub fn sqlite_query(db_id: i32, sql: &str, params_json: &str) -> Result<String, String> {
    if let Some(res) = with_jni(|env, cls| {
        let jsql = env.new_string(sql).map_err(|e| e.to_string())?;
        let jparams = env.new_string(params_json).map_err(|e| e.to_string())?;
        let out = env
            .call_static_method(
                cls,
                "sqliteQuery",
                "(ILjava/lang/String;Ljava/lang/String;)Ljava/lang/String;",
                &[JValue::Int(db_id), JValue::Object(&jsql), JValue::Object(&jparams)],
            )
            .map_err(|e| format!("NativeAdapters.sqliteQuery failed: {e}"))?;
        take_jstring(env, out)
    }) {
        return res;
    }

    let st = fallback().lock().map_err(|_| "lock poisoned".to_string())?;
    let rows = st
        .dbs
        .get(&db_id)
        .ok_or_else(|| format!("Unknown db_id {db_id}"))?;
    let _ = sql;
    Ok(serde_json::json!({ "ok": true, "rows": rows }).to_string())
}

#[cfg(not(feature = "sqlite"))]
pub fn sqlite_query(_db_id: i32, _sql: &str, _params_json: &str) -> Result<String, String> {
    Err("Feature 'sqlite' was stripped at compile time via --specialize".into())
}

#[cfg(feature = "sqlite")]
pub fn sqlite_close(db_id: i32) {
    if with_jni(|env, cls| {
        let _ = env.call_static_method(cls, "sqliteClose", "(I)V", &[JValue::Int(db_id)]);
        Ok(())
    })
    .is_some()
    {
        return;
    }
    if let Ok(mut st) = fallback().lock() {
        st.dbs.remove(&db_id);
    }
}

#[cfg(not(feature = "sqlite"))]
pub fn sqlite_close(_db_id: i32) {}

#[cfg(feature = "keytar")]
pub fn keytar_set(service: &str, account: &str, password: &str) -> Result<(), String> {
    if let Some(res) = with_jni(|env, cls| {
        let js = env.new_string(service).map_err(|e| e.to_string())?;
        let ja = env.new_string(account).map_err(|e| e.to_string())?;
        let jp = env.new_string(password).map_err(|e| e.to_string())?;
        let out = env
            .call_static_method(
                cls,
                "keytarSet",
                "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)Z",
                &[JValue::Object(&js), JValue::Object(&ja), JValue::Object(&jp)],
            )
            .map_err(|e| format!("NativeAdapters.keytarSet failed: {e}"))?;
        if out.z().unwrap_or(false) {
            Ok(())
        } else {
            Err("Android Keystore encryption failed".into())
        }
    }) {
        return res;
    }

    let mut st = fallback().lock().map_err(|_| "lock poisoned".to_string())?;
    st.keytar
        .insert((service.to_string(), account.to_string()), password.to_string());
    Ok(())
}

#[cfg(not(feature = "keytar"))]
pub fn keytar_set(_service: &str, _account: &str, _password: &str) -> Result<(), String> {
    Err("Feature 'keytar' was stripped at compile time via --specialize".into())
}

#[cfg(feature = "keytar")]
pub fn keytar_get(service: &str, account: &str) -> Result<Option<String>, String> {
    if let Some(res) = with_jni(|env, cls| {
        let js = env.new_string(service).map_err(|e| e.to_string())?;
        let ja = env.new_string(account).map_err(|e| e.to_string())?;
        let out = env
            .call_static_method(
                cls,
                "keytarGet",
                "(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;",
                &[JValue::Object(&js), JValue::Object(&ja)],
            )
            .map_err(|e| format!("NativeAdapters.keytarGet failed: {e}"))?;
        let obj = out.l().map_err(|e| e.to_string())?;
        if obj.is_null() {
            Ok(None)
        } else {
            let jstr = JString::from(obj);
            let s = env
                .get_string(&jstr)
                .map_err(|e| e.to_string())?
                .to_string_lossy()
                .into_owned();
            Ok(Some(s))
        }
    }) {
        return res;
    }

    let st = fallback().lock().map_err(|_| "lock poisoned".to_string())?;
    Ok(st
        .keytar
        .get(&(service.to_string(), account.to_string()))
        .cloned())
}

#[cfg(not(feature = "keytar"))]
pub fn keytar_get(_service: &str, _account: &str) -> Result<Option<String>, String> {
    Err("Feature 'keytar' was stripped at compile time via --specialize".into())
}

#[cfg(feature = "keytar")]
pub fn keytar_delete(service: &str, account: &str) -> Result<bool, String> {
    if let Some(res) = with_jni(|env, cls| {
        let js = env.new_string(service).map_err(|e| e.to_string())?;
        let ja = env.new_string(account).map_err(|e| e.to_string())?;
        let out = env
            .call_static_method(
                cls,
                "keytarDelete",
                "(Ljava/lang/String;Ljava/lang/String;)Z",
                &[JValue::Object(&js), JValue::Object(&ja)],
            )
            .map_err(|e| format!("NativeAdapters.keytarDelete failed: {e}"))?;
        Ok(out.z().unwrap_or(false))
    }) {
        return res;
    }

    let mut st = fallback().lock().map_err(|_| "lock poisoned".to_string())?;
    Ok(st
        .keytar
        .remove(&(service.to_string(), account.to_string()))
        .is_some())
}

#[cfg(not(feature = "keytar"))]
pub fn keytar_delete(_service: &str, _account: &str) -> Result<bool, String> {
    Err("Feature 'keytar' was stripped at compile time via --specialize".into())
}

#[cfg(feature = "keytar")]
pub fn keytar_security_level() -> String {
    if let Some(Ok(level)) = with_jni(|env, cls| {
        let out = env
            .call_static_method(cls, "keytarSecurityLevel", "()Ljava/lang/String;", &[])
            .map_err(|e| format!("NativeAdapters.keytarSecurityLevel failed: {e}"))?;
        take_jstring(env, out)
    }) {
        return level;
    }
    "HOST_FALLBACK".to_string()
}

#[cfg(not(feature = "keytar"))]
pub fn keytar_security_level() -> String {
    "DISABLED".to_string()
}

pub fn dialog_open(options_json: &str) -> Result<String, String> {
    if let Some(res) = with_jni(|env, cls| {
        let jopts = env.new_string(options_json).map_err(|e| e.to_string())?;
        let out = env
            .call_static_method(
                cls,
                "showOpenDialog",
                "(Ljava/lang/String;)Ljava/lang/String;",
                &[JValue::Object(&jopts)],
            )
            .map_err(|e| format!("NativeAdapters.showOpenDialog failed: {e}"))?;
        take_jstring(env, out)
    }) {
        return res;
    }
    Ok(r#"{"canceled":true,"filePaths":[]}"#.to_string())
}

pub fn dialog_save(options_json: &str) -> Result<String, String> {
    if let Some(res) = with_jni(|env, cls| {
        let jopts = env.new_string(options_json).map_err(|e| e.to_string())?;
        let out = env
            .call_static_method(
                cls,
                "showSaveDialog",
                "(Ljava/lang/String;)Ljava/lang/String;",
                &[JValue::Object(&jopts)],
            )
            .map_err(|e| format!("NativeAdapters.showSaveDialog failed: {e}"))?;
        take_jstring(env, out)
    }) {
        return res;
    }
    Ok(r#"{"canceled":true,"filePath":""}"#.to_string())
}

#[cfg(test)]
static TEST_SAF_SYNC_ERR: OnceLock<Mutex<Option<String>>> = OnceLock::new();

#[cfg(test)]
pub fn set_test_saf_sync_error(err: Option<String>) {
    let m = TEST_SAF_SYNC_ERR.get_or_init(|| Mutex::new(None));
    if let Ok(mut guard) = m.lock() {
        *guard = err;
    }
}

pub fn sync_saf_path(local_path: &str) -> Result<(), String> {
    #[cfg(test)]
    if let Some(m) = TEST_SAF_SYNC_ERR.get() {
        if let Ok(guard) = m.lock() {
            if let Some(ref err) = *guard {
                return Err(err.clone());
            }
        }
    }

    if let Some(res) = with_jni(|env, cls| {
        let jp = env
            .new_string(local_path)
            .map_err(|e| format!("EIO: SAF JNI new_string error: {e}"))?;
        let out = env
            .call_static_method(
                cls,
                "syncPathToSafIfMapped",
                "(Ljava/lang/String;)Ljava/lang/String;",
                &[JValue::Object(&jp)],
            )
            .map_err(|e| {
                if env.exception_check().unwrap_or(false) {
                    let _ = env.exception_describe();
                    let _ = env.exception_clear();
                }
                format!("EIO: NativeAdapters.syncPathToSafIfMapped JNI error: {e}")
            })?;
        let err_msg = take_jstring(env, out)
            .map_err(|e| format!("EIO: NativeAdapters.syncPathToSafIfMapped return error: {e}"))?;
        if err_msg.is_empty() {
            Ok(())
        } else {
            Err(err_msg)
        }
    }) {
        return res;
    }
    Ok(())
}
