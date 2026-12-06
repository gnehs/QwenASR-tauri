//! MLX device and stream management.

use super::ffi;
use std::sync::OnceLock;

static DEFAULT_STREAM: OnceLock<MlxStream> = OnceLock::new();

pub struct MlxStream {
    pub(crate) ptr: ffi::mlx_stream,
}

unsafe impl Send for MlxStream {}
unsafe impl Sync for MlxStream {}

impl Drop for MlxStream {
    fn drop(&mut self) {
        if !self.ptr.is_null() {
            unsafe { ffi::mlx_stream_free(self.ptr) };
        }
    }
}

pub fn init_mlx(use_gpu: bool) {
    DEFAULT_STREAM.get_or_init(|| {
        let device_type = if use_gpu {
            let mut available = false;
            unsafe { ffi::mlx_metal_is_available(&mut available) };
            if available {
                ffi::mlx_device_type::MLX_GPU
            } else {
                eprintln!("Warning: Metal GPU not available, falling back to CPU");
                ffi::mlx_device_type::MLX_CPU
            }
        } else {
            ffi::mlx_device_type::MLX_CPU
        };

        let device = unsafe { ffi::mlx_device_new_type(device_type, 0) };
        unsafe { ffi::mlx_set_default_device(device) };

        let stream = unsafe { ffi::mlx_stream_new_device(device) };
        unsafe { ffi::mlx_device_free(device) };

        MlxStream { ptr: stream }
    });
}

pub fn default_stream() -> ffi::mlx_stream {
    DEFAULT_STREAM
        .get()
        .expect("MLX not initialized. Call init_mlx() first.")
        .ptr
}

/// Whether the GPU has the neural accelerators (M5 and later) that MLX's NAX
/// matmul kernels run on. Mirrors `mlx::core::metal::is_nax_available`; the
/// build guarantees the kernels and the macOS 26.2 minimum it also checks.
pub fn gpu_has_neural_accelerators() -> bool {
    static NAX: OnceLock<bool> = OnceLock::new();
    *NAX.get_or_init(|| gpu_architecture().is_some_and(|arch| architecture_has_nax(&arch)))
}

fn gpu_architecture() -> Option<String> {
    // SAFETY: the info object and device are freed below, and the string is
    // copied out before the info object that owns it is freed.
    unsafe {
        let device = ffi::mlx_device_new_type(ffi::mlx_device_type::MLX_GPU, 0);
        let mut info = ffi::mlx_device_info_new();
        let mut value: *const std::os::raw::c_char = std::ptr::null();
        let found = ffi::mlx_device_info_get(&mut info, device) == 0
            && ffi::mlx_device_info_get_string(&mut value, info, c"architecture".as_ptr()) == 0
            && !value.is_null();
        let architecture =
            found.then(|| std::ffi::CStr::from_ptr(value).to_string_lossy().into_owned());
        ffi::mlx_device_info_free(info);
        ffi::mlx_device_free(device);
        architecture
    }
}

/// Metal architecture names end in a two-digit generation and a class letter,
/// as in `applegpu_g17s`. Phones (`p`) gain the accelerators a generation later.
fn architecture_has_nax(architecture: &str) -> bool {
    let bytes = architecture.as_bytes();
    let [.., tens, ones, class] = bytes else {
        return false;
    };
    if !tens.is_ascii_digit() || !ones.is_ascii_digit() {
        return false;
    }
    let generation = (tens - b'0') * 10 + (ones - b'0');
    generation >= if *class == b'p' { 18 } else { 17 }
}

pub fn synchronize() {
    let stream = default_stream();
    unsafe { ffi::mlx_synchronize(stream) };
}

#[cfg(test)]
mod tests {
    use super::architecture_has_nax;

    #[test]
    fn neural_accelerators_start_at_m5() {
        assert!(architecture_has_nax("applegpu_g17s"));
        assert!(architecture_has_nax("applegpu_g18g"));
        assert!(!architecture_has_nax("applegpu_g16s"));
        assert!(!architecture_has_nax("applegpu_g15s"));
        assert!(!architecture_has_nax("applegpu_g17p"));
        assert!(architecture_has_nax("applegpu_g18p"));
        assert!(!architecture_has_nax("unknown"));
    }
}
