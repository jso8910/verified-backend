set -e
targets=target/llvm-targets
cargo build --quiet --package cli
target/debug/vb generate $targets --rules tests/unproved-rules --allow-unproved $(target/debug/vb list)
scripts/build-llvm.sh --targets $targets agent-aa138a7318c4d1500 clang llc
