//! The programs that others wrote and that the tests and the benchmark use: which files they
//! have, how to compile and link them, and what they print. The files come from
//! `scripts/fetch-programs.sh`.
use std::{
    env,
    path::{Path, PathBuf},
    time::Duration,
};

use sim::Options;

pub mod lists;

/// The optimization levels of the tests.
pub const LEVELS: [&str; 4] = ["-O0", "-O1", "-O2", "-Os"];

/// A program of several C files.
pub struct Program {
    pub name: String,
    pub files: Vec<PathBuf>,
    /// For Clang.
    pub options: Vec<String>,
    pub linker: &'static [&'static str],
    /// Whether what it prints must be the same as on this machine. Otherwise its exit
    /// status says whether its results are right.
    pub prints_result: bool,
}

/// Some programs define functions of the C library themselves. The first definition
/// wins, which is that of the program.
pub const OWN_LIBRARY: &str = "--allow-multiple-definition";

/// Where `scripts/fetch-programs.sh` puts a repository.
pub fn repository(name: &str) -> PathBuf {
    let named = env::var_os("VB_PROGRAMS").map(PathBuf::from);
    let usual = || Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/programs");
    named.unwrap_or_else(usual).join(name)
}

/// Where the C files of a library by others are, and the options that it needs.
pub struct DeviceLibrary {
    /// Our file in `tests/device-libraries` is `NAME_main.c`.
    pub name: &'static str,
    /// The folder of `scripts/fetch-programs.sh`, and in it those with headers.
    pub repository: &'static str,
    pub headers: &'static [&'static str],
    /// From the folder of the repository.
    pub files: &'static [&'static str],
    pub options: &'static [&'static str],
}

pub const DEVICE_LIBRARIES: [DeviceLibrary; 10] = [
    DeviceLibrary {
        name: "cmsis-dsp",
        repository: "cmsis-dsp",
        headers: &["Include", "PrivateInclude"],
        files: &[
            "Source/ControllerFunctions/arm_pid_init_q31.c",
            "Source/ControllerFunctions/arm_pid_reset_q31.c",
            "Source/FilteringFunctions/arm_biquad_cascade_df1_init_q31.c",
            "Source/FilteringFunctions/arm_biquad_cascade_df1_q31.c",
            "Source/FilteringFunctions/arm_fir_init_q15.c",
            "Source/FilteringFunctions/arm_fir_q15.c",
        ],
        // Its way to compile for processors that are not from ARM.
        options: &["-D__GNUC_PYTHON__"],
    },
    DeviceLibrary {
        name: "cmsis-nn",
        repository: "cmsis-nn",
        headers: &["Include"],
        files: &[
            "Source/ConvolutionFunctions/arm_convolve_get_buffer_sizes_s8.c",
            "Source/ConvolutionFunctions/arm_convolve_s8.c",
            "Source/ConvolutionFunctions/arm_nn_mat_mult_kernel_row_offset_s8_s16.c",
            "Source/ConvolutionFunctions/arm_nn_mat_mult_kernel_s8_s16.c",
            "Source/FullyConnectedFunctions/arm_fully_connected_s8.c",
            "Source/NNSupportFunctions/arm_nn_vec_mat_mult_t_s8.c",
            "Source/NNSupportFunctions/arm_q7_to_q15_with_offset.c",
            "Source/PoolingFunctions/arm_max_pool_s8.c",
            "Source/SoftmaxFunctions/arm_nn_softmax_common_s8.c",
            "Source/SoftmaxFunctions/arm_softmax_s8.c",
        ],
        // The usual way to round is wrong on big-endian machines: it writes into one
        // half of a union.
        options: &["-DCMSIS_NN_USE_SINGLE_ROUNDING"],
    },
    DeviceLibrary {
        name: "heatshrink",
        repository: "heatshrink",
        headers: &[""],
        files: &["heatshrink_decoder.c", "heatshrink_encoder.c"],
        options: &["-DHEATSHRINK_DYNAMIC_ALLOC=0"],
    },
    DeviceLibrary {
        name: "jsmn",
        repository: "jsmn",
        headers: &[""],
        files: &[],
        options: &[],
    },
    DeviceLibrary {
        name: "libcanard",
        repository: "libcanard",
        headers: &["libcanard", "lib/cavl2"],
        files: &["libcanard/canard.c"],
        options: &["-Dstatic_assert=_Static_assert", "-DCANARD_IFACE_COUNT=1"],
    },
    DeviceLibrary {
        name: "littlefs",
        repository: "littlefs",
        headers: &[""],
        files: &["lfs.c", "lfs_util.c"],
        options: &[
            "-DLFS_NO_MALLOC",
            "-DLFS_NO_DEBUG",
            "-DLFS_NO_WARN",
            "-DLFS_NO_ERROR",
        ],
    },
    DeviceLibrary {
        name: "lwip",
        repository: "lwip",
        headers: &["src/include"],
        files: &[
            "src/core/def.c",
            "src/core/inet_chksum.c",
            "src/core/init.c",
            "src/core/ip.c",
            "src/core/mem.c",
            "src/core/memp.c",
            "src/core/netif.c",
            "src/core/pbuf.c",
            "src/core/tcp.c",
            "src/core/tcp_in.c",
            "src/core/tcp_out.c",
            "src/core/timeouts.c",
            "src/core/udp.c",
            "src/core/ipv4/icmp.c",
            "src/core/ipv4/ip4.c",
            "src/core/ipv4/ip4_addr.c",
            "src/core/ipv4/ip4_frag.c",
        ],
        options: &[],
    },
    DeviceLibrary {
        name: "micro-ecc",
        repository: "micro-ecc",
        headers: &[""],
        files: &["uECC.c"],
        // No inline assembly, words of 32 bits, and only the curve P-192.
        options: &[
            "-DuECC_PLATFORM=0",
            "-DuECC_WORD_SIZE=4",
            "-DuECC_SUPPORTS_secp160r1=0",
            "-DuECC_SUPPORTS_secp256r1=0",
            "-DuECC_SUPPORTS_secp224r1=0",
            "-DuECC_SUPPORTS_secp256k1=0",
            "-DuECC_SUPPORT_COMPRESSED_POINT=0",
        ],
    },
    DeviceLibrary {
        name: "monocypher",
        repository: "monocypher",
        headers: &["src"],
        files: &["src/monocypher.c"],
        options: &[],
    },
    DeviceLibrary {
        name: "printf",
        repository: "printf",
        headers: &[""],
        files: &["printf.c"],
        options: &["-DPRINTF_DISABLE_SUPPORT_FLOAT"],
    },
];

/// How many instructions a program may run, unless it is known to need more.
pub const USUAL_STEPS: u64 = 500_000_000;

/// The limits for programs that are known to run long. All others get less, so that
/// a program that hangs stops soon.
pub const LARGE: Options = Options {
    max_steps: 4_000_000_000,
    max_time: Duration::from_secs(45 * 60),
    records_executed: false,
    has_interrupts: false,
};
