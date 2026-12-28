#!/bin/sh
set -eu

# Called only by Invoke-DmDockerJob.ps1. All writable output remains in the
# mounted project temporary directory and the wrapper evidence directory.
: "${CARGO_TARGET_DIR:=/build-cache/target}"
export CARGO_TARGET_DIR
export TMPDIR=/build-cache/tmp
mkdir -p "$CARGO_TARGET_DIR" "$TMPDIR"
export CARGO_HOME=/build-cache/cargo
if [ ! -d "$CARGO_HOME/registry" ]; then
    mkdir -p "$CARGO_HOME"
    cp -a /usr/local/cargo/registry "$CARGO_HOME/registry"
fi

rustc -Vv > /dm-evidence/toolchain.txt
cargo -V >> /dm-evidence/toolchain.txt
x86_64-w64-mingw32-gcc --version >> /dm-evidence/toolchain.txt
sha256sum Cargo.toml Cargo.lock > /dm-evidence/source-inputs.sha256
sha256sum tools/dm-build/build.sh tools/dm-build/Invoke-SmoothBuild.ps1 \
    > /dm-evidence/build-tools.sha256
find crates -type f -not -path '*/target/*' -print0 \
    | sort -z | xargs -0 sha256sum >> /dm-evidence/source-inputs.sha256

cargo test --locked --offline -p smooth-core -p smooth-motion -p smooth-shapes --jobs 4
cargo build --release --locked --offline --target x86_64-pc-windows-gnu \
    -p smooth-shell --bin dmpulse --jobs 4

# The shell is Windows-only. Cross-compile its test harness for type/link
# validation; never try to execute that Windows executable in this Linux job.
if cargo test --release --locked --offline --no-run \
    --target x86_64-pc-windows-gnu -p smooth-shell --jobs 4 \
    > /dm-evidence/windows-tests-compile.log 2>&1; then
    cat /dm-evidence/windows-tests-compile.log
    printf '%s\n' '{"target":"x86_64-pc-windows-gnu","profile":"release","package":"smooth-shell","compiled":true,"executed":false}' \
        > /dm-evidence/windows-tests-build.json
else
    code=$?
    cat /dm-evidence/windows-tests-compile.log
    exit "$code"
fi

artifact="$CARGO_TARGET_DIR/x86_64-pc-windows-gnu/release/dmpulse.exe"
test -s "$artifact"
cp "$artifact" /dm-evidence/dmpulse.exe
sha256sum /dm-evidence/dmpulse.exe > /dm-evidence/SHA256SUMS.txt
x86_64-w64-mingw32-objdump -x /dm-evidence/dmpulse.exe > /dm-evidence/dmpulse-pe.txt
grep -aq 'requestedExecutionLevel level="asInvoker" uiAccess="false"' /dm-evidence/dmpulse.exe
printf '\nBUILT_AND_VERIFIED_FILE: /dm-evidence/dmpulse.exe\n'
