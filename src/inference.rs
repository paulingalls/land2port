#[cfg(target_arch = "aarch64")]
pub(crate) fn run<T: Send>(call: impl FnOnce() -> T + Send) -> T {
    // ONNX Runtime 1.24.2 Arm KleidiAI convolutions retain input-dependent
    // entries in caller-thread TLS maps. Ending the thread releases them.
    // Remove this when the bundled runtime fixes the cache lifetime or a
    // verified disable option replaces it. CUDA reuses caller-thread state,
    // so keep the existing thread on other architectures.
    std::thread::scope(|scope| match scope.spawn(call).join() {
        Ok(value) => value,
        Err(panic) => std::panic::resume_unwind(panic),
    })
}

#[cfg(not(target_arch = "aarch64"))]
pub(crate) fn run<T: Send>(call: impl FnOnce() -> T + Send) -> T {
    call()
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_arm_moves_inference_off_the_calling_thread() {
        let caller = std::thread::current().id();
        let same_thread = super::run(|| std::thread::current().id() == caller);
        assert_eq!(same_thread, !cfg!(target_arch = "aarch64"));
    }
}
