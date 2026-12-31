//! The programs that others wrote and that the tests and the benchmark use: which files they
//! have, how to compile and link them, and what they print. The files come from
//! `scripts/fetch-programs.sh`.
use std::{
    env,
    path::{Path, PathBuf},
    time::Duration,
};

use sim::Options;

use crate::{ONLY_USED, PROGRAMS, Tools, c_files, entries, host_output, options_of, outside, stem};

pub mod lists;

/// The optimization levels of the tests.
pub const LEVELS: [&str; 4] = ["-O0", "-O1", "-O2", "-Os"];

/// A program of one or more C files.
#[derive(Clone, Debug)]
pub struct Program {
    pub name: String,
    pub files: Vec<PathBuf>,
    /// For Clang, also on this machine.
    pub options: Vec<String>,
    /// For Clang, only for the target. They come before the others.
    pub target_options: &'static [&'static str],
    pub linker: &'static [&'static str],
    pub prints: Prints,
}

/// What a program should print. Its exit status must be 0 in any case.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Prints {
    /// It checks its results itself.
    Nothing,
    SameAsHere,
    /// It checks its results itself, and what it prints does not matter.
    Anything,
}

impl Program {
    /// Clang's options for the target, besides the level.
    pub fn clang(&self) -> Vec<&str> {
        let own = self.options.iter().map(|option| &**option);
        self.target_options.iter().copied().chain(own).collect()
    }

    /// What it should print, as for [`crate::check`]. `prefix` keeps the files of parallel
    /// tests apart.
    pub fn expected(&self, tools: &Tools, prefix: &str) -> Option<Result<Vec<u8>, String>> {
        match self.prints {
            Prints::Nothing => Some(Ok(vec![])),
            Prints::SameAsHere => {
                let name = format!("{prefix}{}", self.name);
                let options: Vec<_> = self.options.iter().map(|option| &**option).collect();
                Some(host_output(tools, &name, &self.files, &options))
            }
            Prints::Anything => None,
        }
    }
}

/// For Clang. Others' programs have many warnings, and call the whole C library.
pub const OF_OTHERS: &[&str] = &["-w", "-fhosted"];

/// Programs that are kept together.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Suite {
    /// Our own in `tests/c`, which are not in the benchmark.
    C,
    Embench,
    TacleBench,
    DeviceLibraries,
}

impl Suite {
    /// As `tests/benchmark.txt` writes it.
    pub fn name(self) -> &'static str {
        match self {
            Self::C => "C",
            Self::Embench => "Embench",
            Self::TacleBench => "TACLeBench",
            Self::DeviceLibraries => "DeviceLibraries",
        }
    }

    /// The one with this [`Self::name`].
    pub fn named(name: &str) -> Result<Self, String> {
        let all = [
            Self::C,
            Self::Embench,
            Self::TacleBench,
            Self::DeviceLibraries,
        ];
        let found = all.into_iter().find(|suite| suite.name() == name);
        found.ok_or_else(|| format!("there is no suite {name}"))
    }

    /// All of its programs, **for the tests of a finished compiler.** Nobody may measure the
    /// hidden half of the benchmark, so what measures takes the names of programs from its
    /// caller instead: [`crate::measure::named`].
    pub fn programs(self) -> Result<Vec<Program>, String> {
        match self {
            Self::C => own_programs(),
            Self::Embench => embench(),
            Self::TacleBench => tacle_bench(),
            Self::DeviceLibraries => device_libraries(),
        }
    }

    /// The lists of programs that cannot work, with their names, for [`lists::read_lists`].
    pub fn left_out(self) -> &'static [(&'static str, &'static str)] {
        match self {
            Self::C | Self::DeviceLibraries => &[],
            Self::Embench => &[(
                lists::LEFT_OUT,
                include_str!("../../../tests/embench/left-out.txt"),
            )],
            Self::TacleBench => &[(
                lists::LEFT_OUT,
                include_str!("../../../tests/tacle-bench/left-out.txt"),
            )],
        }
    }

    /// The list of its large programs, for [`lists::read_large`].
    pub fn large(self) -> &'static str {
        match self {
            Self::TacleBench => include_str!("../../../tests/tacle-bench/large.txt"),
            Self::C | Self::Embench | Self::DeviceLibraries => "",
        }
    }
}

fn own_programs() -> Result<Vec<Program>, String> {
    let files = crate::programs()?.into_iter();
    let program = |file: PathBuf| Program {
        name: stem(&file).to_owned(),
        options: vec![],
        target_options: options_of(&file),
        files: vec![file],
        linker: &[],
        prints: Prints::SameAsHere,
    };
    Ok(files.map(program).collect())
}

/// A folder of ours in `tests`.
fn own_folder(name: &str) -> PathBuf {
    Path::new(PROGRAMS).with_file_name(name)
}

/// The programs of Embench check their results themselves.
fn embench() -> Result<Vec<Program>, String> {
    let embench = outside("VB_EMBENCH", "embench/embench-iot")?;
    let [support, sources] = ["support", "src"].map(|name| embench.join(name));
    let common = [
        own_folder("embench").join("board.c"),
        support.join("main.c"),
        support.join("beebsc.c"),
    ];
    let mut folders = entries(&sources)?;
    folders.retain(|path| path.is_dir());
    let program = |folder: PathBuf| {
        Ok(Program {
            name: stem(&folder).to_owned(),
            files: [c_files(&folder)?, common.to_vec()].concat(),
            options: vec![
                "-DWARMUP_HEAT=1".to_owned(),
                "-DGLOBAL_SCALE_FACTOR=1".to_owned(),
                format!("-I{}", support.display()),
            ],
            target_options: &["-w"],
            linker: &[ONLY_USED],
            prints: Prints::Nothing,
        })
    };
    folders.into_iter().map(program).collect()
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

/// Most programs of TACLeBench check their results themselves. For the others, a file in
/// `tests/tacle-bench` prints the result, which is compared with that of this machine, or
/// checks it.
fn tacle_bench() -> Result<Vec<Program>, String> {
    let own = own_folder("tacle-bench");
    let bench = repository("tacle-bench").join("bench");
    let mut programs = vec![];
    // Those in `parallel` are made of several tasks.
    for folder in ["app", "kernel", "sequential", "test"] {
        for folder in entries(&bench.join(folder))? {
            let name = folder.file_name().unwrap().to_str().unwrap();
            let mut files = c_files(&folder)?;
            let result = own.join(format!("{name}_result.c"));
            let mut options = vec![];
            let mut prints = Prints::Nothing;
            if result.exists() {
                // `main` of the program gets another name.
                options.push("-Dmain=program_main".to_owned());
                files.push(result);
                prints = Prints::SameAsHere;
            }
            programs.push(Program {
                name: name.to_owned(),
                files,
                options,
                target_options: OF_OTHERS,
                linker: &[OWN_LIBRARY, ONLY_USED],
                prints,
            });
        }
    }
    let with_result = programs.iter().filter(|p| p.prints == Prints::SameAsHere);
    match with_result.count() {
        10 => Ok(programs),
        _ => Err(
            "without its file in tests/tacle-bench, nothing checks the result of a \
                  program"
                .to_owned(),
        ),
    }
}

/// Libraries that real devices use, each with a small program of our own in
/// `tests/device-libraries`. What it prints is compared with this machine. Those with
/// cryptography also compare their results with official test vectors.
fn device_libraries() -> Result<Vec<Program>, String> {
    let own = own_folder("device-libraries");
    let names = DEVICE_LIBRARIES.map(|library| format!("{}_main", library.name));
    let written = c_files(&own)?;
    if !written.iter().map(|file| stem(file)).eq(&names) {
        return Err("a program in tests/device-libraries has no entry".to_owned());
    }
    let programs = DEVICE_LIBRARIES.map(|library| {
        let name = library.name;
        let root = repository("device-libraries").join(library.repository);
        let mut files = vec![own.join(format!("{name}_main.c"))];
        files.extend(library.files.iter().map(|file| root.join(file)));
        let headers = library.headers.iter().map(|path| root.join(path));
        // Our configuration files, if the library needs any.
        let headers = headers.chain([own.join(name)]);
        let headers = headers.map(|path| format!("-I{}", path.display()));
        let options = library.options.iter().map(|option| option.to_string());
        Program {
            name: name.to_owned(),
            files,
            options: headers.chain(options).collect(),
            target_options: OF_OTHERS,
            linker: &[OWN_LIBRARY, ONLY_USED],
            prints: Prints::SameAsHere,
        }
    });
    Ok(programs.into())
}

/// Where the C files of a library by others are, and the options that it needs.
struct DeviceLibrary {
    /// Our file in `tests/device-libraries` is `NAME_main.c`.
    name: &'static str,
    /// The folder of `scripts/fetch-programs.sh`, and in it those with headers.
    repository: &'static str,
    headers: &'static [&'static str],
    /// From the folder of the repository.
    files: &'static [&'static str],
    options: &'static [&'static str],
}

const DEVICE_LIBRARIES: [DeviceLibrary; 10] = [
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

/// The limits of a program, without simulated interrupts.
pub fn limits(is_large: bool) -> Options {
    match is_large {
        true => LARGE,
        false => Options::steps(USUAL_STEPS),
    }
}
