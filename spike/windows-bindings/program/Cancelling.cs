namespace Hoard.Spike;

/// What a program does by hand to have a Rust future dropped: the generated method with the
/// future's handle kept, so that it can be cancelled. It uses the generated file's own
/// internals, which are reached only from the same assembly, and is written once a method.
static class Cancelling {
    public static async Task Hold(Probe probe, CancellationToken token) {
        token.ThrowIfCancellationRequested();
        var future = probe.CallWithPointer(_UniFFILib.uniffi_hoard_windows_spike_fn_method_probe_hold);
        // Waits for a cancel under way when disposed, so that none follows the free.
        var registration = token.Register(() => _UniFFILib.ffi_hoard_windows_spike_rust_future_cancel_void(future));
        try {
            await _UniFFIAsync.UniffiRustCallAsync(
                future,
                _UniFFILib.ffi_hoard_windows_spike_rust_future_poll_void,
                _UniFFILib.ffi_hoard_windows_spike_rust_future_complete_void,
                done => {
                    registration.Dispose();
                    _UniFFILib.ffi_hoard_windows_spike_rust_future_free_void(done);
                },
                NullCallStatusErrorHandler.INSTANCE);
        } catch (InternalException) when (token.IsCancellationRequested) {
            // The generated code does not know a cancelled call's status, 3.
            throw new OperationCanceledException(token);
        }
    }

    /// Another C# object of the same Rust one.
    public static Probe Twin(Probe probe) => new(FfiConverterTypeProbe.INSTANCE.Lower(probe));
}
