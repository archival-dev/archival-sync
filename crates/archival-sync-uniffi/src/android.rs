use jni::{
    errors::ThrowRuntimeExAndDefault,
    jni_mangle,
    objects::{JClass, JObject},
    EnvUnowned,
};

/// `dev.archival.sync.engine.Platform.init(context)`, which the app calls once before it makes an
/// engine: certificates are verified through the Android system, which needs the app's context.
#[jni_mangle("dev.archival.sync.engine.Platform")]
pub fn init<'caller>(
    mut env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
    context: JObject<'caller>,
) {
    env.with_env(|env| rustls_platform_verifier::android::init_with_env(env, context))
        .resolve::<ThrowRuntimeExAndDefault>();
}
