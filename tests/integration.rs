use assert_cmd::Command;
use assert_cmd::cargo::cargo_bin_cmd;
use predicates::prelude::*;
use std::io::Write;
use tempfile::NamedTempFile;

fn lat() -> Command {
    // Most tests are validating cat-compatible behavior. `lat` defaults to "lat mode"
    // (headings, -R parsing, directory listing, numbering), so opt into plain-cat
    // behavior for the default test helper.
    let mut cmd = cargo_bin_cmd!("lat");
    cmd.arg("-C");
    cmd
}

fn lat_default() -> Command {
    cargo_bin_cmd!("lat")
}

fn temp_file(content: &str) -> NamedTempFile {
    let mut f = NamedTempFile::new().unwrap();
    f.write_all(content.as_bytes()).unwrap();
    f.flush().unwrap();
    f
}

fn temp_file_bytes(content: &[u8]) -> NamedTempFile {
    let mut f = NamedTempFile::new().unwrap();
    f.write_all(content).unwrap();
    f.flush().unwrap();
    f
}

#[cfg(unix)]
fn run_fifo(suffix: &str, content: &str) -> std::process::Output {
    use std::process::{Command as ProcessCommand, Stdio};

    let dir = tempfile::tempdir().unwrap();
    let fifo = dir.path().join("input.fifo");
    assert!(
        ProcessCommand::new("mkfifo")
            .arg(&fifo)
            .status()
            .unwrap()
            .success()
    );

    let mut child = ProcessCommand::new(env!("CARGO_BIN_EXE_lat"))
        .arg(format!("{}{suffix}", fifo.display()))
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();

    let writer_path = fifo.clone();
    let writer_content = content.as_bytes().to_vec();
    let writer = std::thread::spawn(move || {
        let mut output = std::fs::OpenOptions::new()
            .write(true)
            .open(writer_path)
            .unwrap();
        output.write_all(&writer_content).unwrap();
    });

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while child.try_wait().unwrap().is_none() {
        if std::time::Instant::now() >= deadline {
            child.kill().unwrap();
            let result = child.wait_with_output().unwrap();
            panic!(
                "lat timed out reading FIFO: {}",
                String::from_utf8_lossy(&result.stderr)
            );
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }

    let result = child.wait_with_output().unwrap();
    writer.join().unwrap();
    result
}

// The alpha.txt fixture from coreutils
const ALPHA: &str = "abcde\nfghij\nklmno\npqrst\nuvwxyz\n";
const NONEWLINE: &str = "text without a trailing newline";

/// Generate the 256.txt fixture: bytes 0x00..=0xFF (byte 0x0A is the natural newline)
fn fixture_256() -> Vec<u8> {
    (0..=255u8).collect()
}

// ===========================================================================
// Adapted from coreutils tests/by-util/test_cat.rs
// Tests that require uutests-specific features (set_stdout, run_no_wait,
// close_stdout, limit(), fixtures directory) are adapted where feasible
// and noted as skipped where not.
// ===========================================================================

// -- test_output_simple --
#[test]
fn gnu_output_simple() {
    let f = temp_file(ALPHA);
    lat().arg(f.path()).assert().success().stdout(ALPHA);
}

#[test]
fn crlf_range_numbering_per_file_range() {
    let f = temp_file_bytes(b"a\r\nb\r\nc\r\nd\r\ne\r\n");
    let spec = format!("{}@1:3", f.path().display());
    lat()
        .arg("-R")
        .arg("-n")
        .arg(spec)
        .assert()
        .success()
        .stdout("     1\ta\r\n     2\tb\r\n     3\tc\r\n");
}

#[test]
fn crlf_range_numbering_global_range() {
    let f = temp_file_bytes(b"a\r\nb\r\nc\r\nd\r\ne\r\n");
    lat()
        .arg("-n")
        .arg("-r")
        .arg("1:3")
        .arg(f.path())
        .assert()
        .success()
        .stdout("     1\ta\r\n     2\tb\r\n     3\tc\r\n");
}

#[test]
fn crlf_squeeze_blank_treats_crlf_like_lf() {
    // Two blank lines between a and b: CRLF CRLF. With -s, this becomes one blank line.
    let f = temp_file_bytes(b"a\r\n\r\n\r\nb\r\n");
    lat()
        .arg("-s")
        .arg(f.path())
        .assert()
        .success()
        .stdout("a\r\n\r\nb\r\n");
}

// -- test_no_options (file arg and stdin) --
#[test]
fn gnu_no_options_empty() {
    let f = temp_file("");
    lat().arg(f.path()).assert().success().stdout("");
    lat().write_stdin("").assert().success().stdout("");
}

#[test]
fn gnu_no_options_alpha() {
    let f = temp_file(ALPHA);
    lat().arg(f.path()).assert().success().stdout(ALPHA);
    lat().write_stdin(ALPHA).assert().success().stdout(ALPHA);
}

#[test]
fn gnu_no_options_nonewline() {
    let f = temp_file(NONEWLINE);
    lat().arg(f.path()).assert().success().stdout(NONEWLINE);
    lat()
        .write_stdin(NONEWLINE)
        .assert()
        .success()
        .stdout(NONEWLINE);
}

// -- test_no_options_big_input --
#[test]
fn gnu_no_options_big_input() {
    for n in [
        0,
        1,
        42,
        16 * 1024 - 7,
        16 * 1024 - 1,
        16 * 1024,
        16 * 1024 + 1,
        16 * 1024 + 3,
        32 * 1024,
        64 * 1024,
        80 * 1024,
        96 * 1024,
        112 * 1024,
        128 * 1024,
    ] {
        let data: Vec<u8> = (0..n).map(|i| (i % 256) as u8).collect();
        let f = temp_file_bytes(&data);
        lat()
            .arg(f.path())
            .assert()
            .success()
            .stdout(predicates::ord::eq(data));
    }
}

// -- test_directory --
#[test]
fn gnu_directory() {
    let dir = tempfile::tempdir().unwrap();
    lat()
        .arg(dir.path())
        .assert()
        .failure()
        .stderr(predicate::str::contains("Is a directory"));
}

// -- test_directory_and_file --
#[test]
fn gnu_directory_and_file() {
    let dir = tempfile::tempdir().unwrap();
    // With alpha content
    let f = temp_file(ALPHA);
    lat()
        .arg(dir.path())
        .arg(f.path())
        .assert()
        .failure()
        .stderr(predicate::str::contains("Is a directory"))
        .stdout(ALPHA);
    // With empty content
    let f2 = temp_file("");
    lat()
        .arg(dir.path())
        .arg(f2.path())
        .assert()
        .failure()
        .stderr(predicate::str::contains("Is a directory"))
        .stdout("");
    // With nonewline content
    let f3 = temp_file(NONEWLINE);
    lat()
        .arg(dir.path())
        .arg(f3.path())
        .assert()
        .failure()
        .stderr(predicate::str::contains("Is a directory"))
        .stdout(NONEWLINE);
}

// -- test_three_directories_and_file_and_stdin --
#[test]
#[cfg(unix)]
fn gnu_three_directories_and_file_and_stdin() {
    let dir = tempfile::tempdir().unwrap();
    let d1 = dir.path().join("d1");
    let d2 = dir.path().join("d2");
    let d3 = dir.path().join("d3");
    std::fs::create_dir(&d1).unwrap();
    std::fs::create_dir(&d2).unwrap();
    std::fs::create_dir(&d3).unwrap();

    let alpha_f = temp_file(ALPHA);
    let nonewline_f = temp_file(NONEWLINE);

    lat()
        .arg(&d1)
        .arg(alpha_f.path())
        .arg("-")
        .arg("/nonexistent_file_for_test_xyz")
        .arg(nonewline_f.path())
        .arg(&d2)
        .arg(&d3)
        .write_stdin("stdout bytes")
        .assert()
        .failure()
        .stderr(predicate::str::contains("Is a directory"))
        .stderr(predicate::str::contains("No such file"))
        .stdout(predicate::str::contains("abcde"))
        .stdout(predicate::str::contains("stdout bytes"))
        .stdout(predicate::str::contains(NONEWLINE));
}

// -- test_output_multi_files_print_all_chars --
#[test]
fn gnu_output_multi_files_print_all_chars() {
    let alpha_f = temp_file(ALPHA);
    let data_256 = fixture_256();
    let f256 = temp_file_bytes(&data_256);

    let expected = "     1\tabcde$\n     2\tfghij$\n     3\tklmno$\n     4\tpqrst$\n     \
         5\tuvwxyz$\n     1\t^@^A^B^C^D^E^F^G^H^I$\n     \
         2\t^K^L^M^N^O^P^Q^R^S^T^U^V^W^X^Y^Z^[^\\^]^^^_ \
         !\"#$%&'()*+,-./0123456789:;\
         <=>?@ABCDEFGHIJKLMNOPQRSTUVWXYZ[\\]^_`abcdefghijklmnopqrstuvwxyz{|}~^?M-^@M-^AM-^\
         BM-^CM-^DM-^EM-^FM-^GM-^HM-^IM-^JM-^KM-^LM-^MM-^NM-^OM-^PM-^QM-^RM-^SM-^TM-^UM-^V\
         M-^WM-^XM-^YM-^ZM-^[M-^\\M-^]M-^^M-^_M- \
         M-!M-\"M-#M-$M-%M-&M-'M-(M-)M-*M-+M-,M--M-.M-/M-0M-1M-2M-3M-4M-5M-6M-7M-8M-9M-:\
         M-;M-<M-=M->M-?M-@M-AM-BM-CM-DM-EM-FM-GM-HM-IM-JM-KM-LM-MM-NM-OM-PM-QM-RM-SM-TM-U\
         M-VM-WM-XM-YM-ZM-[M-\\M-]M-^M-_M-`M-aM-bM-cM-dM-eM-fM-gM-hM-iM-jM-kM-lM-mM-nM-oM-\
         pM-qM-rM-sM-tM-uM-vM-wM-xM-yM-zM-{M-|M-}M-~M-^?";

    lat()
        .arg(alpha_f.path())
        .arg(f256.path())
        .args(["-A", "-n"])
        .assert()
        .success()
        .stdout(expected);
}

// -- test_output_multi_files_print_all_chars_repeated (duplicate flags) --
#[test]
fn gnu_output_multi_files_print_all_chars_repeated() {
    let alpha_f = temp_file(ALPHA);
    let data_256 = fixture_256();
    let f256 = temp_file_bytes(&data_256);

    let expected = "     1\tabcde$\n     2\tfghij$\n     3\tklmno$\n     4\tpqrst$\n     \
         5\tuvwxyz$\n     1\t^@^A^B^C^D^E^F^G^H^I$\n     \
         2\t^K^L^M^N^O^P^Q^R^S^T^U^V^W^X^Y^Z^[^\\^]^^^_ \
         !\"#$%&'()*+,-./0123456789:;\
         <=>?@ABCDEFGHIJKLMNOPQRSTUVWXYZ[\\]^_`abcdefghijklmnopqrstuvwxyz{|}~^?M-^@M-^AM-^\
         BM-^CM-^DM-^EM-^FM-^GM-^HM-^IM-^JM-^KM-^LM-^MM-^NM-^OM-^PM-^QM-^RM-^SM-^TM-^UM-^V\
         M-^WM-^XM-^YM-^ZM-^[M-^\\M-^]M-^^M-^_M- \
         M-!M-\"M-#M-$M-%M-&M-'M-(M-)M-*M-+M-,M--M-.M-/M-0M-1M-2M-3M-4M-5M-6M-7M-8M-9M-:\
         M-;M-<M-=M->M-?M-@M-AM-BM-CM-DM-EM-FM-GM-HM-IM-JM-KM-LM-MM-NM-OM-PM-QM-RM-SM-TM-U\
         M-VM-WM-XM-YM-ZM-[M-\\M-]M-^M-_M-`M-aM-bM-cM-dM-eM-fM-gM-hM-iM-jM-kM-lM-mM-nM-oM-\
         pM-qM-rM-sM-tM-uM-vM-wM-xM-yM-zM-{M-|M-}M-~M-^?";

    // -A -n -A -n (repeated flags should work identically)
    lat()
        .arg(alpha_f.path())
        .arg(f256.path())
        .args(["-A", "-n", "-A", "-n"])
        .assert()
        .success()
        .stdout(expected);
}

// -- test_numbered_lines_no_trailing_newline --
#[test]
fn gnu_numbered_lines_no_trailing_newline() {
    let f1 = temp_file(NONEWLINE);
    let f2 = temp_file(ALPHA);
    lat()
        .arg(f1.path())
        .arg(f2.path())
        .arg("-n")
        .assert()
        .success()
        .stdout(
            "     1\ttext without a trailing newlineabcde\n     1\tfghij\n     \
             2\tklmno\n     3\tpqrst\n     4\tuvwxyz\n",
        );
}

// -- test_numbered_lines_with_crlf --
#[test]
fn gnu_numbered_lines_with_crlf() {
    lat()
        .arg("-n")
        .write_stdin("Hello\r\nWorld")
        .assert()
        .success()
        .stdout("     1\tHello\r\n     2\tWorld");
}

// -- test_stdin_show_nonprinting (with param variants) --
#[test]
fn gnu_stdin_show_nonprinting() {
    for param in ["-v", "--show-nonprinting"] {
        lat()
            .arg(param)
            .write_stdin("\t\0\n")
            .assert()
            .success()
            .stdout("\t^@\n");
    }
}

#[test]
fn gnu_stdin_show_nonprinting_repeated() {
    lat()
        .args(["-v", "-v"])
        .write_stdin("\t\0\n")
        .assert()
        .success()
        .stdout("\t^@\n");
}

// -- test_stdin_show_tabs (with param variants) --
#[test]
fn gnu_stdin_show_tabs() {
    for param in ["-T", "--show-tabs"] {
        lat()
            .arg(param)
            .write_stdin("\t\0\n")
            .assert()
            .success()
            .stdout("^I\0\n");
    }
}

#[test]
fn gnu_stdin_show_tabs_repeated() {
    lat()
        .args(["-T", "-T"])
        .write_stdin("\t\0\n")
        .assert()
        .success()
        .stdout("^I\0\n");
}

// -- test_stdin_show_ends (with param variants) --
#[test]
fn gnu_stdin_show_ends() {
    for param in ["-E", "--show-ends"] {
        lat()
            .args([param, "-"])
            .write_stdin("\t\0\n\t")
            .assert()
            .success()
            .stdout("\t\0$\n\t");
    }
}

#[test]
fn gnu_stdin_show_ends_repeated() {
    lat()
        .args(["-E", "-E", "-"])
        .write_stdin("\t\0\n\t")
        .assert()
        .success()
        .stdout("\t\0$\n\t");
}

// -- test_squeeze_all_files --
#[test]
fn gnu_squeeze_all_files() {
    let f1 = temp_file("a\n\n");
    let f2 = temp_file("\n\nb");
    lat()
        .args(["-s"])
        .arg(f1.path())
        .arg(f2.path())
        .assert()
        .success()
        .stdout("a\n\nb");
}

// -- test_squeeze_all_files_repeated --
#[test]
fn gnu_squeeze_all_files_repeated() {
    let f1 = temp_file("a\n\n");
    let f2 = temp_file("\n\nb");
    lat()
        .arg("-s")
        .arg(f1.path())
        .arg(f2.path())
        .arg("-s")
        .assert()
        .success()
        .stdout("a\n\nb");
}

// -- test_show_ends_crlf --
#[test]
fn gnu_show_ends_crlf() {
    lat()
        .arg("-E")
        .write_stdin("a\nb\r\n\rc\n\r\n\r")
        .assert()
        .success()
        .stdout("a$\nb^M$\n\rc$\n^M$\n\r");
}

// -- test_stdin_show_all (with param variants) --
#[test]
fn gnu_stdin_show_all() {
    for param in ["-A", "--show-all"] {
        lat()
            .arg(param)
            .write_stdin("\t\0\n")
            .assert()
            .success()
            .stdout("^I^@$\n");
    }
}

// -- test_stdin_nonprinting_and_endofline --
#[test]
fn gnu_stdin_nonprinting_and_endofline() {
    // -e = -vE
    lat()
        .arg("-e")
        .write_stdin("\t\0\n")
        .assert()
        .success()
        .stdout("\t^@$\n");
}

// -- test_stdin_nonprinting_and_endofline_repeated --
#[test]
fn gnu_stdin_nonprinting_and_endofline_repeated() {
    lat()
        .args(["-e", "-e"])
        .write_stdin("\t\0\n")
        .assert()
        .success()
        .stdout("\t^@$\n");
}

// -- test_stdin_nonprinting_and_tabs --
#[test]
fn gnu_stdin_nonprinting_and_tabs() {
    // -t = -vT
    lat()
        .arg("-t")
        .write_stdin("\t\0\n")
        .assert()
        .success()
        .stdout("^I^@\n");
}

// -- test_stdin_nonprinting_and_tabs_repeated --
#[test]
fn gnu_stdin_nonprinting_and_tabs_repeated() {
    lat()
        .args(["-t", "-t"])
        .write_stdin("\t\0\n")
        .assert()
        .success()
        .stdout("^I^@\n");
}

// -- test_stdin_tabs_no_newline --
#[test]
fn gnu_stdin_tabs_no_newline() {
    lat()
        .arg("-T")
        .write_stdin("\ta")
        .assert()
        .success()
        .stdout("^Ia");
}

// -- test_stdin_squeeze_blank (with param variants) --
#[test]
fn gnu_stdin_squeeze_blank() {
    for param in ["-s", "--squeeze-blank"] {
        lat()
            .arg(param)
            .write_stdin("\n\na\n\n\n\n\nb\n\n\n")
            .assert()
            .success()
            .stdout("\na\n\nb\n\n");
    }
}

// -- test_stdin_number_non_blank (with param variants) --
#[test]
fn gnu_stdin_number_non_blank() {
    for param in ["-b", "--number-nonblank"] {
        lat()
            .arg(param)
            .arg("-")
            .write_stdin("\na\nb\n\n\nc")
            .assert()
            .success()
            .stdout("\n     1\ta\n     2\tb\n\n\n     3\tc");
    }
}

#[test]
fn gnu_stdin_number_non_blank_repeated() {
    lat()
        .args(["-b", "-b"])
        .arg("-")
        .write_stdin("\na\nb\n\n\nc")
        .assert()
        .success()
        .stdout("\n     1\ta\n     2\tb\n\n\n     3\tc");
}

// -- test_non_blank_overrides_number --
#[test]
fn gnu_non_blank_overrides_number() {
    for param in ["-b", "--number-nonblank"] {
        lat()
            .args([param, "-"])
            .write_stdin("\na\nb\n\n\nc")
            .assert()
            .success()
            .stdout("\n     1\ta\n     2\tb\n\n\n     3\tc");
    }
}

// -- test_non_blank_overrides_number_even_when_present --
#[test]
fn gnu_non_blank_overrides_number_even_when_present() {
    lat()
        .args(["-n", "-b", "-n"])
        .write_stdin("\na\nb\n\n\nc")
        .assert()
        .success()
        .stdout("\n     1\ta\n     2\tb\n\n\n     3\tc");
}

// -- test_squeeze_blank_before_numbering --
#[test]
fn gnu_squeeze_blank_before_numbering() {
    for param in ["-s", "--squeeze-blank"] {
        lat()
            .args([param, "-n", "-"])
            .write_stdin("a\n\n\nb")
            .assert()
            .success()
            .stdout("     1\ta\n     2\t\n     3\tb");
    }
}

// -- test_u_ignored --
#[test]
fn gnu_u_ignored() {
    let param = "-u";
    lat()
        .arg(param)
        .write_stdin("hello")
        .assert()
        .success()
        .stdout("hello");
}

#[test]
fn gnu_u_ignored_repeated() {
    lat()
        .args(["-u", "-u"])
        .write_stdin("hello")
        .assert()
        .success()
        .stdout("hello");
}

// -- test_domain_socket --
#[test]
#[cfg(unix)]
fn gnu_domain_socket() {
    use std::os::unix::net::UnixListener;
    let dir = tempfile::tempdir().unwrap();
    let sock_path = dir.path().join("sock");
    let _listener = UnixListener::bind(&sock_path).expect("failed to create socket");

    lat()
        .arg(&sock_path)
        .assert()
        .failure()
        .stderr(predicate::str::contains("No such device or address"));
}

// -- test_error_loop (symlink loop) --
#[test]
#[cfg(unix)]
#[cfg(not(target_os = "openbsd"))]
fn gnu_error_loop() {
    let dir = tempfile::tempdir().unwrap();
    let p1 = dir.path().join("1");
    let p2 = dir.path().join("2");
    let p3 = dir.path().join("3");
    std::os::unix::fs::symlink(&p2, &p1).unwrap();
    std::os::unix::fs::symlink(&p3, &p2).unwrap();
    std::os::unix::fs::symlink(&p1, &p3).unwrap();

    lat().arg(&p1).assert().failure().stderr(
        predicate::str::contains("Too many levels of symbolic links").or(predicate::str::contains(
            "Too many symbolic links encountered",
        )),
    );
}

// -- test_write_fast_read_error (permission denied) --
#[test]
#[cfg(unix)]
fn gnu_write_fast_read_error() {
    use std::os::unix::fs::PermissionsExt;
    let f = temp_file("content");
    let mut perms = std::fs::metadata(f.path()).unwrap().permissions();
    perms.set_mode(0o000);
    std::fs::set_permissions(f.path(), perms.clone()).unwrap();

    let result = lat().arg(f.path()).assert().failure();
    result.stderr(predicate::str::contains("Permission denied"));

    // Restore permissions so temp file cleanup works
    perms.set_mode(0o644);
    std::fs::set_permissions(f.path(), perms).unwrap();
}

// -- Numbering resets for each file --
#[test]
fn numbering_resets_for_each_file() {
    let f1 = temp_file("a\nb\n");
    let f2 = temp_file("c\nd\n");
    lat()
        .arg("-n")
        .arg(f1.path())
        .arg(f2.path())
        .assert()
        .success()
        .stdout("     1\ta\n     2\tb\n     1\tc\n     2\td\n");
}

// -- File not found error doesn't prevent other files --
#[test]
fn gnu_file_not_found_and_file() {
    let f = temp_file("content\n");
    lat()
        .arg("/nonexistent_xyz_987")
        .arg(f.path())
        .assert()
        .failure()
        .stderr(
            predicate::str::contains("No such file")
                .or(predicate::str::contains("cannot find the file specified")),
        )
        .stdout("content\n");
}

// -- 256 byte full nonprinting test --
#[test]
fn gnu_256_all_bytes_nonprinting() {
    // All 256 byte values through -v
    let data_256 = fixture_256();
    let f = temp_file_bytes(&data_256);

    // Expected: bytes 0-8 as ^@..^H, byte 9 (tab) kept as-is, newline (0x0A in fixture),
    // bytes 11-31 as ^K..^_, bytes 32-126 as-is, byte 127 as ^?, bytes 128-255 as M- notation
    lat()
        .arg("-A")
        .arg("-n")
        .arg(f.path())
        .assert()
        .success()
        .stdout(predicate::str::contains("^@^A^B^C^D^E^F^G^H^I$"))
        .stdout(predicate::str::contains(
            "^K^L^M^N^O^P^Q^R^S^T^U^V^W^X^Y^Z^[^\\^]^^^_",
        ))
        .stdout(predicate::str::contains("^?M-^@M-^A"))
        .stdout(predicate::str::contains("M-~M-^?"));
}

// -- Control chars (low bytes) --
#[test]
fn gnu_control_chars_nonprinting() {
    let input: Vec<u8> = vec![0, 1, 2, 3, 4, 5, 6, 7, 8, 31, 127];
    let f = temp_file_bytes(&input);
    lat()
        .arg("-v")
        .arg(f.path())
        .assert()
        .success()
        .stdout("^@^A^B^C^D^E^F^G^H^_^?");
}

// -- High bytes (128+) --
#[test]
fn gnu_high_bytes_nonprinting() {
    let f = temp_file_bytes(&[128, 159, 160, 254, 255]);
    lat()
        .arg("-v")
        .arg(f.path())
        .assert()
        .success()
        .stdout("M-^@M-^_M- M-~M-^?");
}

// -- DEL byte --
#[test]
fn gnu_del_nonprinting() {
    let f = temp_file_bytes(&[127]);
    lat()
        .arg("-v")
        .arg(f.path())
        .assert()
        .success()
        .stdout("^?");
}

// ===========================================================================
// Tests that are NOT directly adaptable from coreutils (noted for reference):
//
// - test_cat_broken_pipe_nonzero_and_message: requires libc pipe + set_stdout
// - test_fifo_symlink: requires mkfifo + run_no_wait
// - test_closes_file_descriptors: requires rlimit
// - test_broken_pipe: requires /dev/zero + close_stdout
// - test_piped_to_regular_file: requires set_stdout to file
// - test_piped_to_dev_null: requires set_stdout to /dev/null
// - test_piped_to_dev_full: requires set_stdout to /dev/full (Linux only)
// - test_dev_random: requires run_no_wait + stdout_exact_bytes
// - test_dev_full: requires run_no_wait + stdout_only_bytes
// - test_dev_full_show_all: requires run_no_wait
// - test_write_fast_fallthrough_uses_flush: requires /proc/1/cmdline (Linux)
// - test_write_to_self_empty: requires set_stdout
// - test_write_to_self: requires set_stdout
// - test_successful_write_to_read_write_self: requires set_stdout
// - test_failed_write_to_read_write_self: requires set_stdout
// - test_cat_non_utf8_paths: requires OsStr::from_bytes (Linux)
// - test_appending_same_input_output: requires set_stdin + set_stdout
// - test_uchild_when_no_capture_reading_from_infinite_source: requires run_no_wait
// - test_child_when_pipe_in: requires run_no_wait
// - test_write_error_handling: requires set_stdout to /dev/full
// - test_version_help_dev_full: requires set_stdout to /dev/full
// - test_cat_eintr_handling: tests internal reader, not CLI
// ===========================================================================

// ===========================================================================
// lat-specific feature tests
// ===========================================================================

// --- Basic cat behavior ---

#[test]
fn basic_cat_file() {
    let f = temp_file("hello world\n");
    lat()
        .arg(f.path())
        .assert()
        .success()
        .stdout("hello world\n");
}

#[test]
fn basic_cat_stdin() {
    lat()
        .write_stdin("hello\n")
        .assert()
        .success()
        .stdout("hello\n");
}

#[test]
fn cat_multiple_files() {
    let f1 = temp_file("aaa\n");
    let f2 = temp_file("bbb\n");
    lat()
        .arg(f1.path())
        .arg(f2.path())
        .assert()
        .success()
        .stdout("aaa\nbbb\n");
}

#[test]
fn cat_stdin_dash() {
    lat()
        .arg("-")
        .write_stdin("from stdin\n")
        .assert()
        .success()
        .stdout("from stdin\n");
}

// --- Line ranges ---

#[test]
fn line_range_single() {
    let f = temp_file("a\nb\nc\nd\ne\n");
    lat()
        .args(["-r", "3"])
        .arg(f.path())
        .assert()
        .success()
        .stdout("c\n");
}

#[test]
fn line_range_from_to() {
    let f = temp_file("a\nb\nc\nd\ne\n");
    lat()
        .args(["-r", "2:4"])
        .arg(f.path())
        .assert()
        .success()
        .stdout("b\nc\nd\n");
}

#[test]
fn line_range_open_start() {
    let f = temp_file("a\nb\nc\nd\ne\n");
    lat()
        .args(["-r", ":2"])
        .arg(f.path())
        .assert()
        .success()
        .stdout("a\nb\n");
}

#[test]
fn line_range_open_end() {
    let f = temp_file("a\nb\nc\n");
    lat()
        .args(["-r", "2:"])
        .arg(f.path())
        .assert()
        .success()
        .stdout("b\nc\n");
}

#[test]
fn line_range_with_number() {
    let f = temp_file("a\nb\nc\nd\ne\n");
    lat()
        .args(["-n", "-r", "2:4"])
        .arg(f.path())
        .assert()
        .success()
        // Verify right-aligned padding (6-wide number field + tab)
        .stdout("     2\tb\n     3\tc\n     4\td\n");
}

#[test]
fn multiple_ranges() {
    let f = temp_file("a\nb\nc\nd\ne\nf\n");
    lat()
        .args(["-r", "1:2", "-r", "5:6"])
        .arg(f.path())
        .assert()
        .success()
        .stdout("a\nb\ne\nf\n");
}

#[test]
fn range_with_squeeze_blank() {
    let f = temp_file("a\n\n\n\nb\nc\n");
    lat()
        .args(["-s", "-r", "1:5"])
        .arg(f.path())
        .assert()
        .success()
        .stdout("a\n\nb\n");
}

#[test]
fn range_beyond_file() {
    let f = temp_file("a\nb\n");
    lat()
        .args(["-r", "5:10"])
        .arg(f.path())
        .assert()
        .success()
        .stdout("");
}

#[test]
fn range_entire_file() {
    let f = temp_file("a\nb\nc\n");
    lat()
        .args(["-r", "1:"])
        .arg(f.path())
        .assert()
        .success()
        .stdout("a\nb\nc\n");
}

// --- Negative (from-end) line ranges ---

#[test]
fn negative_range_tail() {
    let f = temp_file("a\nb\nc\nd\ne\n");
    lat()
        .args(["-r", "-2:"])
        .arg(f.path())
        .assert()
        .success()
        .stdout("d\ne\n");
}

#[test]
fn negative_range_attached_and_equals_forms() {
    let f = temp_file("a\nb\nc\nd\ne\n");
    lat()
        .arg("-r-2:")
        .arg(f.path())
        .assert()
        .success()
        .stdout("d\ne\n");
    lat()
        .arg("-r=-2:")
        .arg(f.path())
        .assert()
        .success()
        .stdout("d\ne\n");
}

#[test]
fn negative_range_single_line() {
    let f = temp_file("a\nb\nc\n");
    lat()
        .args(["-r", "-1"])
        .arg(f.path())
        .assert()
        .success()
        .stdout("c\n");
}

#[test]
fn negative_range_end_bound() {
    // :-4 on 5 lines = lines 1 through 2 (4th-from-last)
    let f = temp_file("a\nb\nc\nd\ne\n");
    lat()
        .args(["-r", ":-4"])
        .arg(f.path())
        .assert()
        .success()
        .stdout("a\nb\n");
}

#[test]
fn negative_range_mixed_sign() {
    let f = temp_file("a\nb\nc\nd\ne\n");
    lat()
        .args(["-r", "2:-2"])
        .arg(f.path())
        .assert()
        .success()
        .stdout("b\nc\nd\n");
}

#[test]
fn negative_range_window() {
    let f = temp_file("a\nb\nc\nd\ne\nf\n");
    lat()
        .args(["-r", "-4:-3"])
        .arg(f.path())
        .assert()
        .success()
        .stdout("c\nd\n");
}

#[test]
fn negative_range_start_clamped() {
    // Like tail -100 on a short file: show everything
    let f = temp_file("a\nb\nc\n");
    lat()
        .args(["-r", "-100:"])
        .arg(f.path())
        .assert()
        .success()
        .stdout("a\nb\nc\n");
}

#[test]
fn negative_range_resolves_empty() {
    let f = temp_file("a\nb\nc\n");
    lat()
        .args(["-r", ":-100"])
        .arg(f.path())
        .assert()
        .success()
        .stdout("");
}

#[test]
fn negative_range_reversed_error() {
    let f = temp_file("a\nb\nc\n");
    lat()
        .args(["-r", "-2:-3"])
        .arg(f.path())
        .assert()
        .failure()
        .stderr(predicate::str::contains("invalid line range"));
}

#[test]
fn negative_range_per_file_resolution() {
    // A global -r -2: shows the last 2 lines of EACH file
    let f1 = temp_file("a\nb\nc\nd\ne\n");
    let f2 = temp_file("x\ny\nz\n");
    lat()
        .args(["-n", "-r", "-2:"])
        .arg(f1.path())
        .arg(f2.path())
        .assert()
        .success()
        .stdout("     4\td\n     5\te\n     2\ty\n     3\tz\n");
}

#[test]
fn negative_range_numbering_matches_file_position() {
    let f = temp_file("a\nb\nc\nd\ne\n");
    lat()
        .args(["-n", "-r", "-2:"])
        .arg(f.path())
        .assert()
        .success()
        .stdout("     4\td\n     5\te\n");
}

#[test]
fn negative_range_no_trailing_newline() {
    let f = temp_file("a\nb\nc");
    lat()
        .args(["-r", "-2:"])
        .arg(f.path())
        .assert()
        .success()
        .stdout("b\nc");
}

#[test]
fn negative_range_missing_file_errors() {
    let dir = tempfile::tempdir().unwrap();
    lat()
        .args(["-r", "-2:"])
        .arg(dir.path().join("missing.txt"))
        .assert()
        .failure()
        .stderr(
            predicate::str::contains("No such file")
                .or(predicate::str::contains("cannot find the file specified")),
        );
}

// --- File headings ---

#[test]
fn heading_custom_template() {
    let f = temp_file("hello\n");
    let path_str = f.path().to_str().unwrap();
    lat()
        .args(["--heading==== {} ===\\n"])
        .arg(f.path())
        .assert()
        .success()
        .stdout(predicate::str::starts_with(format!(
            "=== {path_str} ===\nhello\n"
        )));
}

#[test]
fn heading_basename_placeholder() {
    let f = temp_file("hello\n");
    let basename = f.path().file_name().unwrap().to_str().unwrap();
    lat()
        .args(["--heading=### {/}\\n"])
        .arg(f.path())
        .assert()
        .success()
        .stdout(predicate::str::starts_with(format!(
            "### {basename}\nhello\n"
        )));
}

#[test]
fn custom_heading_enables_headings_in_cat_mode() {
    let f = temp_file("hi\n");
    lat()
        .args(["--heading=[{}]\\n"])
        .arg(f.path())
        .assert()
        .success()
        .stdout(predicate::str::contains("["))
        .stdout(predicate::str::contains("]"));
}

#[test]
fn bare_heading_takes_no_filename_argument_and_omits_redirected_border() {
    let f = temp_file("hi\n");
    let path_str = f.path().to_str().unwrap();
    let newline = if cfg!(windows) { "\r\n" } else { "\n" };
    lat_default()
        .args(["--heading", "--cat"])
        .env("COLUMNS", "200")
        .arg(f.path())
        .assert()
        .success()
        .stdout(format!(
            "{newline}─── {path_str} (1 shown / 1 total){newline}hi\n"
        ));
}

#[test]
fn last_heading_flag_wins() {
    let f = temp_file("hi\n");
    let newline = if cfg!(windows) { "\r\n" } else { "\n" };
    let path = f.path().display();
    let builtin = format!("{newline}─── {path} (1 shown / 1 total){newline}hi\n");
    for (flags, expected) in [
        (["--heading=old", "--no-heading"], "hi\n"),
        (["--no-heading", "--heading=new\\n"], "new\nhi\n"),
        (["--heading=old", "--heading=new\\n"], "new\nhi\n"),
        (["--heading=old", "--heading"], builtin.as_str()),
        (["--no-heading", "--heading"], builtin.as_str()),
    ] {
        lat()
            .args(flags)
            .arg(f.path())
            .assert()
            .success()
            .stdout(expected.to_owned());
    }
}

#[test]
fn no_heading_in_lat_mode_keeps_numbering() {
    let f = temp_file("hi\n");
    lat_default()
        .arg("--no-heading")
        .arg(f.path())
        .assert()
        .success()
        .stdout("     1\thi\n");
}

#[test]
fn redirected_custom_heading_omits_only_doubled_placeholders() {
    let f = temp_file("hi\n");
    lat()
        .args([r"--heading=left{{#T}}{{/}}{{*=}}{2*=}\n"])
        .env("COLUMNS", "120")
        .arg(f.path())
        .assert()
        .success()
        .stdout("left==\nhi\n");
}

#[test]
fn heading_multiple_files() {
    let f1 = temp_file("aaa\n");
    let f2 = temp_file("bbb\n");
    let p1 = f1.path().to_str().unwrap().to_string();
    let p2 = f2.path().to_str().unwrap().to_string();
    lat()
        .arg("--heading")
        .arg(f1.path())
        .arg(f2.path())
        .assert()
        .success()
        .stdout(predicate::str::contains(&p1))
        .stdout(predicate::str::contains(&p2))
        .stdout(predicate::str::contains("aaa\n"))
        .stdout(predicate::str::contains("bbb\n"));
}

#[test]
fn heading_parent_placeholder() {
    let f = temp_file("x\n");
    lat()
        .args(["--heading={//}\\n"])
        .arg(f.path())
        .assert()
        .success()
        .stdout(predicate::str::contains(
            f.path().parent().unwrap().to_str().unwrap(),
        ));
}

#[test]
fn heading_no_ext_placeholder() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("test.txt");
    std::fs::write(&path, "x\n").unwrap();
    let path_str = path.to_str().unwrap();
    let no_ext = &path_str[..path_str.len() - 4]; // strip ".txt"
    lat()
        .args(["--heading={.}\\n"])
        .arg(&path)
        .assert()
        .success()
        .stdout(predicate::str::starts_with(format!("{no_ext}\nx\n")));
}

// --- Error handling ---

#[test]
fn directory_error() {
    let dir = tempfile::tempdir().unwrap();
    lat()
        .arg(dir.path())
        .assert()
        .failure()
        .stderr(predicate::str::contains("Is a directory"));
}

#[test]
fn missing_file_error() {
    lat()
        .arg("/nonexistent_file_abc123")
        .assert()
        .failure()
        .stderr(
            predicate::str::contains("No such file")
                .or(predicate::str::contains("cannot find the file specified")),
        );
}

#[test]
fn invalid_range_error() {
    lat()
        .args(["-r", "abc"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("invalid line range"));
}

#[test]
fn reversed_range_error() {
    lat()
        .args(["-r", "10:5"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("greater than"));
}

#[test]
fn zero_range_error() {
    lat()
        .args(["-r", "0"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("line numbers start at 1"));
}

#[test]
fn invalid_template_error() {
    lat()
        .args(["--heading={unclosed"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("unclosed placeholder"));
}

#[test]
fn invalid_template_unknown_escape() {
    lat()
        .args(["--heading=\\q"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("unknown escape"));
}

// --- Combinations ---

#[test]
fn number_and_show_ends() {
    let f = temp_file("a\nb\n");
    lat()
        .args(["-n", "-E"])
        .arg(f.path())
        .assert()
        .success()
        .stdout("     1\ta$\n     2\tb$\n");
}

#[test]
fn number_and_show_all() {
    let f = temp_file("\x01\t\n");
    lat()
        .args(["-n", "-A"])
        .arg(f.path())
        .assert()
        .success()
        .stdout("     1\t^A^I$\n");
}

#[test]
fn squeeze_and_number() {
    let f = temp_file("a\n\n\n\nb\n");
    lat()
        .args(["-s", "-n"])
        .arg(f.path())
        .assert()
        .success()
        .stdout("     1\ta\n     2\t\n     3\tb\n");
}

// --- Empty input ---

#[test]
fn empty_file() {
    let f = temp_file("");
    lat().arg(f.path()).assert().success().stdout("");
}

#[test]
fn empty_stdin() {
    lat().write_stdin("").assert().success().stdout("");
}

// --- Bug regression tests ---

// Bug #1: -r skipping a long line (>31KB) that spans multiple read buffers
// would double-count file_line because at_line_start stayed true across chunks.
#[test]
fn range_skip_long_line() {
    // 40KB line (larger than the 31KB read buffer) on line 1, short line 2
    let long_line = "X".repeat(40 * 1024);
    let content = format!("{long_line}\nshort\n");
    let f = temp_file(&content);
    // Select only line 2
    lat()
        .args(["-r", "2"])
        .arg(f.path())
        .assert()
        .success()
        .stdout("short\n");
}

#[test]
fn range_skip_long_line_with_numbering() {
    let long_line = "X".repeat(40 * 1024);
    let content = format!("{long_line}\nline2\nline3\n");
    let f = temp_file(&content);
    // Select lines 2-3, verify numbering reflects original file positions
    lat()
        .args(["-n", "-r", "2:3"])
        .arg(f.path())
        .assert()
        .success()
        .stdout(predicate::str::contains("2\tline2"))
        .stdout(predicate::str::contains("3\tline3"));
}

#[test]
fn range_include_long_line() {
    // Ensure a long line IN range still works correctly
    let long_line = "Y".repeat(40 * 1024);
    let content = format!("first\n{long_line}\nthird\n");
    let f = temp_file(&content);
    lat()
        .args(["-r", "2"])
        .arg(f.path())
        .assert()
        .success()
        .stdout(format!("{long_line}\n"));
}

// Bug #2: -r across multiple files when first file lacks trailing newline.
// file_line was reset but at_line_start was not, so file2's first line
// was not range-checked.
#[test]
fn range_multifile_no_trailing_newline() {
    let f1 = temp_file("no-newline");
    let f2 = temp_file("line1\nline2\nline3\n");
    // Select only line 1 from each file
    lat()
        .args(["-r", "1"])
        .arg(f1.path())
        .arg(f2.path())
        .assert()
        .success()
        .stdout("no-newlineline1\n");
}

#[test]
fn range_multifile_no_trailing_newline_line2() {
    let f1 = temp_file("no-newline");
    let f2 = temp_file("line1\nline2\nline3\n");
    // Select only line 2 — should get line2 from file2, nothing from file1
    lat()
        .args(["-r", "2"])
        .arg(f1.path())
        .arg(f2.path())
        .assert()
        .success()
        .stdout("line2\n");
}

// Bug #5: write_lines flushed on every read chunk. Verify large output
// with transforms still produces correct results after moving flush to per-file.
#[test]
fn large_file_with_transforms() {
    // 200KB file with numbering — exercises multiple read iterations
    let lines: Vec<String> = (1..=5000).map(|i| format!("line {i}")).collect();
    let content = lines.join("\n") + "\n";
    let f = temp_file(&content);
    lat()
        .args(["-n"])
        .arg(f.path())
        .assert()
        .success()
        .stdout(predicate::str::starts_with("     1\tline 1\n"))
        .stdout(predicate::str::contains("5000\tline 5000\n"));
}

#[test]
fn large_file_with_range_and_squeeze() {
    // Big file, range + squeeze — exercises flush-per-file with multiple features
    let mut content = String::new();
    for i in 1..=3000 {
        content.push_str(&format!("line {i}\n"));
        if i % 100 == 0 {
            content.push('\n');
            content.push('\n');
        }
    }
    let f = temp_file(&content);
    lat()
        .args(["-s", "-r", "1:500"])
        .arg(f.path())
        .assert()
        .success()
        .stdout(predicate::str::starts_with("line 1\n"))
        .stdout(predicate::str::contains("line 100\n"));
}

// --- Range-mode number padding (#4) ---

#[test]
fn range_number_padding_single_digit() {
    let f = temp_file("a\nb\nc\n");
    // Exact output: 6-wide right-aligned number + tab
    lat()
        .args(["-n", "-r", "1"])
        .arg(f.path())
        .assert()
        .success()
        .stdout("     1\ta\n");
}

#[test]
fn range_number_padding_multi_digit() {
    // 12 lines, select line 10-12 — verify padding with 2-digit numbers
    let lines: Vec<String> = (1..=12).map(|i| format!("line{i}")).collect();
    let content = lines.join("\n") + "\n";
    let f = temp_file(&content);
    lat()
        .args(["-n", "-r", "10:12"])
        .arg(f.path())
        .assert()
        .success()
        .stdout("    10\tline10\n    11\tline11\n    12\tline12\n");
}

// --- Template: null byte in fill string (#7) ---

#[test]
fn template_fill_with_null_bytes() {
    // Ensure null bytes in template don't cause sentinel collision
    let f = temp_file("hi\n");
    // \u0000 produces a null byte — this used to collide with the sentinel
    lat()
        .args(["--heading=\\u0000{*=}\\n"])
        .arg(f.path())
        .assert()
        .success()
        .stdout(predicate::str::contains("hi"));
}

// --- Missing coverage: -B, --path-separator, fill remainder (#10) ---

#[test]
fn absolute_paths_flag() {
    let f = temp_file("content\n");
    let abs = std::fs::canonicalize(f.path()).unwrap();
    lat()
        .args(["-B", "--heading={}\\n"])
        .arg(f.path())
        .assert()
        .success()
        .stdout(predicate::str::starts_with(format!(
            "{}\ncontent\n",
            abs.display()
        )));
}

#[test]
fn path_separator_flag() {
    let dir = tempfile::tempdir().unwrap();
    let file_path = dir.path().join("sub").join("test.txt");
    std::fs::create_dir_all(file_path.parent().unwrap()).unwrap();
    std::fs::write(&file_path, "data\n").unwrap();
    lat()
        .args(["--path-separator", "::", "--heading={}\\n"])
        .arg(&file_path)
        .assert()
        .success()
        // Path separators should be replaced
        .stdout(predicate::str::contains("::sub::test.txt"));
}

// ===========================================================================
// -R, --at-range (per-file ranges via FILE@RANGE syntax)
// ===========================================================================

#[test]
fn at_range_basic() {
    let f = temp_file("a\nb\nc\nd\ne\n");
    let path = f.path().to_str().unwrap();
    lat()
        .arg("-R")
        .arg(format!("{path}@2:4"))
        .assert()
        .success()
        .stdout("b\nc\nd\n");
}

#[test]
fn at_range_single_line() {
    let f = temp_file("a\nb\nc\n");
    let path = f.path().to_str().unwrap();
    lat()
        .arg("-R")
        .arg(format!("{path}@2"))
        .assert()
        .success()
        .stdout("b\n");
}

#[test]
fn at_range_open_end() {
    let f = temp_file("a\nb\nc\nd\n");
    let path = f.path().to_str().unwrap();
    lat()
        .arg("-R")
        .arg(format!("{path}@3:"))
        .assert()
        .success()
        .stdout("c\nd\n");
}

#[test]
fn at_range_open_start() {
    let f = temp_file("a\nb\nc\nd\n");
    let path = f.path().to_str().unwrap();
    lat()
        .arg("-R")
        .arg(format!("{path}@:2"))
        .assert()
        .success()
        .stdout("a\nb\n");
}

#[test]
fn at_range_no_range_shows_whole_file() {
    let f = temp_file("a\nb\nc\n");
    lat()
        .arg("-R")
        .arg(f.path())
        .assert()
        .success()
        .stdout("a\nb\nc\n");
}

#[test]
fn at_range_different_ranges_per_file() {
    let f1 = temp_file("a\nb\nc\n");
    let f2 = temp_file("x\ny\nz\n");
    let p1 = f1.path().to_str().unwrap();
    let p2 = f2.path().to_str().unwrap();
    lat()
        .arg("-R")
        .arg(format!("{p1}@1"))
        .arg(format!("{p2}@3"))
        .assert()
        .success()
        .stdout("a\nz\n");
}

#[test]
fn at_range_same_file_different_ranges() {
    let f = temp_file("a\nb\nc\nd\n");
    let path = f.path().to_str().unwrap();
    lat()
        .arg("-R")
        .arg(format!("{path}@1:2"))
        .arg(format!("{path}@3:4"))
        .assert()
        .success()
        .stdout("a\nb\nc\nd\n");
}

#[test]
fn at_range_mixed_ranged_and_full() {
    let f1 = temp_file("a\nb\n");
    let f2 = temp_file("x\ny\nz\n");
    let p1 = f1.path().to_str().unwrap();
    lat()
        .arg("-R")
        .arg(format!("{p1}@1"))
        .arg(f2.path())
        .assert()
        .success()
        .stdout("a\nx\ny\nz\n");
}

#[test]
fn at_range_with_numbering() {
    let f = temp_file("a\nb\nc\nd\n");
    let path = f.path().to_str().unwrap();
    lat()
        .args(["-R", "-n"])
        .arg(format!("{path}@2:3"))
        .assert()
        .success()
        .stdout("     2\tb\n     3\tc\n");
}

#[test]
fn at_range_stdin_bare_works() {
    lat()
        .arg("-R")
        .arg("-")
        .write_stdin("hello\n")
        .assert()
        .success()
        .stdout("hello\n");
}

#[test]
fn at_range_stdin_with_range() {
    lat()
        .arg("-R")
        .arg("-@2:3")
        .write_stdin("a\nb\nc\nd\ne\n")
        .assert()
        .success()
        .stdout("b\nc\n");
}

#[test]
fn at_range_stdin_with_range_no_dash() {
    lat()
        .arg("-R")
        .arg("@2:3")
        .write_stdin("a\nb\nc\nd\ne\n")
        .assert()
        .success()
        .stdout("b\nc\n");
}

#[test]
fn at_range_stdin_with_range_no_dash_default_mode() {
    lat()
        .arg("@2:3")
        .write_stdin("a\nb\nc\nd\ne\n")
        .assert()
        .success()
        .stdout("b\nc\n");
}

#[test]
#[cfg(unix)]
fn at_range_dev_stdin_positive() {
    lat_default()
        .arg("/dev/stdin@1:2")
        .write_stdin("a\nb\nc\n")
        .assert()
        .success()
        .stdout(predicate::str::contains("(2 shown /  total)"))
        .stdout(predicate::str::contains("     1\ta\n     2\tb\n"));
}

#[test]
#[cfg(unix)]
fn at_range_dev_stdin_open() {
    lat_default()
        .arg("/dev/stdin@2:")
        .write_stdin("a\nb\nc\n")
        .assert()
        .success()
        .stdout(predicate::str::contains("     2\tb\n     3\tc\n"));
}

#[test]
#[cfg(unix)]
fn at_range_dev_stdin_stacked() {
    lat_default()
        .arg("/dev/stdin@1@3")
        .write_stdin("a\nb\nc\n")
        .assert()
        .success()
        .stdout(predicate::str::contains("(2 shown /  total)"))
        .stdout(predicate::str::contains("     1\ta\n     3\tc\n"));
}

#[test]
#[cfg(unix)]
fn at_range_dev_stdin_negative() {
    lat_default()
        .arg("/dev/stdin@-2:")
        .write_stdin("a\nb\nc\nd\n")
        .assert()
        .success()
        .stdout(predicate::str::contains("(2 shown / 4 total)"))
        .stdout(predicate::str::contains("     3\tc\n     4\td\n"));
}

#[test]
#[cfg(unix)]
fn at_range_dev_fd_zero() {
    lat_default()
        .arg("/dev/fd/0@2:3")
        .write_stdin("a\nb\nc\nd\n")
        .assert()
        .success()
        .stdout(predicate::str::contains("     2\tb\n     3\tc\n"));
}

#[test]
#[cfg(unix)]
fn at_range_fifo_positive_is_read_once() {
    let output = run_fifo("@2:3", "a\nb\nc\nd\n");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains("(2 shown /  total)"), "{stdout}");
    assert!(stdout.contains("     2\tb\n     3\tc\n"), "{stdout}");
}

#[test]
#[cfg(unix)]
fn at_range_fifo_negative_is_buffered_once() {
    let output = run_fifo("@-2:", "a\nb\nc\nd\n");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains("(2 shown / 4 total)"), "{stdout}");
    assert!(stdout.contains("     3\tc\n     4\td\n"), "{stdout}");
}

#[test]
fn at_range_negative_tail() {
    let f = temp_file("a\nb\nc\nd\ne\n");
    let path = f.path().to_str().unwrap();
    lat()
        .arg("-R")
        .arg(format!("{path}@-2:"))
        .assert()
        .success()
        .stdout("d\ne\n");
}

#[test]
fn at_range_negative_single() {
    let f = temp_file("a\nb\nc\n");
    let path = f.path().to_str().unwrap();
    lat()
        .arg("-R")
        .arg(format!("{path}@-1"))
        .assert()
        .success()
        .stdout("c\n");
}

#[test]
fn at_range_negative_per_file() {
    let f1 = temp_file("a\nb\nc\nd\ne\n");
    let f2 = temp_file("x\ny\nz\n");
    let p1 = f1.path().to_str().unwrap();
    let p2 = f2.path().to_str().unwrap();
    lat()
        .arg("-R")
        .arg(format!("{p1}@-1:"))
        .arg(format!("{p2}@-2:"))
        .assert()
        .success()
        .stdout("e\ny\nz\n");
}

#[test]
fn at_range_negative_stdin() {
    lat()
        .arg("-R")
        .arg("-@-2:")
        .write_stdin("a\nb\nc\nd\ne\n")
        .assert()
        .success()
        .stdout("d\ne\n");
}

#[test]
fn at_range_negative_stdin_no_dash() {
    lat()
        .arg("-R")
        .arg("@-2:")
        .write_stdin("a\nb\nc\nd\ne\n")
        .assert()
        .success()
        .stdout("d\ne\n");
}

#[test]
fn at_range_negative_heading_counts() {
    // Default lat mode: heading shows resolved shown/total counts
    let f = temp_file("a\nb\nc\nd\ne\n");
    let path = f.path().to_str().unwrap();
    lat_default()
        .arg(format!("{path}@-2:"))
        .assert()
        .success()
        .stdout(predicate::str::contains("(2 shown / 5 total)"))
        .stdout(predicate::str::contains("     4\td\n     5\te\n"));
}

#[test]
fn at_range_negative_stdin_separator_knows_total() {
    // Buffering stdin to resolve from-end bounds makes {#T} known
    lat_default()
        .arg("@-2:")
        .write_stdin("a\nb\nc\nd\n")
        .assert()
        .success()
        .stdout(predicate::str::contains("(2 shown / 4 total)"));
}

#[test]
fn at_range_stacked_ranges() {
    let f = temp_file("a\nb\nc\nd\ne\nf\n");
    let path = f.path().to_str().unwrap();
    lat()
        .arg("-R")
        .arg(format!("{path}@1:2@4:5"))
        .assert()
        .success()
        .stdout("a\nb\nd\ne\n");
}

#[test]
fn at_range_stacked_out_of_order_outputs_ascending() {
    let f = temp_file("a\nb\nc\nd\ne\nf\n");
    let path = f.path().to_str().unwrap();
    lat()
        .arg("-R")
        .arg(format!("{path}@4:5@1:2"))
        .assert()
        .success()
        .stdout("a\nb\nd\ne\n");
}

#[test]
fn at_range_stacked_overlapping_merge() {
    let f = temp_file("a\nb\nc\nd\ne\n");
    let path = f.path().to_str().unwrap();
    lat()
        .arg("-R")
        .arg(format!("{path}@1:3@2:4"))
        .assert()
        .success()
        .stdout("a\nb\nc\nd\n");
}

#[test]
fn at_range_stacked_with_negative() {
    let f = temp_file("a\nb\nc\nd\ne\nf\n");
    let path = f.path().to_str().unwrap();
    lat()
        .arg("-R")
        .arg(format!("{path}@1:2@-1"))
        .assert()
        .success()
        .stdout("a\nb\nf\n");
}

#[test]
fn at_range_stacked_many() {
    let f = temp_file("a\nb\nc\nd\ne\nf\ng\nh\n");
    let path = f.path().to_str().unwrap();
    lat()
        .arg("-R")
        .arg(format!("{path}@1@3@5@7:8"))
        .assert()
        .success()
        .stdout("a\nc\ne\ng\nh\n");
}

#[test]
fn at_range_stacked_stdin() {
    lat()
        .arg("-R")
        .arg("-@1:2@4:")
        .write_stdin("a\nb\nc\nd\ne\n")
        .assert()
        .success()
        .stdout("a\nb\nd\ne\n");
}

#[test]
fn at_range_stacked_stdin_bare() {
    lat()
        .arg("@2@4:5")
        .write_stdin("a\nb\nc\nd\ne\n")
        .assert()
        .success()
        .stdout("b\nd\ne\n");
}

#[test]
fn at_range_stacked_heading_counts() {
    let f = temp_file("a\nb\nc\nd\ne\nf\n");
    let path = f.path().to_str().unwrap();
    lat_default()
        .arg(format!("{path}@1:2@4:5"))
        .assert()
        .success()
        .stdout(predicate::str::contains("(4 shown / 6 total)"));
}

#[test]
fn at_range_stacked_literal_filename_stops_stripping() {
    // A file literally named "file@2" plus a stacked range: stripping stops
    // once the remaining string exists on disk
    let dir = tempfile::tempdir().unwrap();
    let weird_name = dir.path().join("file@2");
    std::fs::write(&weird_name, "x\ny\nz\n").unwrap();
    lat()
        .arg("-R")
        .arg(format!("{}@1:2", weird_name.display()))
        .assert()
        .success()
        .stdout("x\ny\n");
}

#[test]
fn at_range_stacked_unparseable_tail_treated_as_filename() {
    // Rightmost segment fails to parse → whole arg is a (missing) filename
    lat()
        .arg("-R")
        .arg("/nonexistent@1:2@banana")
        .assert()
        .failure()
        .stderr(
            predicate::str::contains("No such file")
                .or(predicate::str::contains("cannot find the file specified")),
        );
}

#[test]
fn at_range_stdin_preserves_order() {
    let f1 = temp_file("file1\n");
    let f2 = temp_file("file2\n");
    lat()
        .arg("-R")
        .arg(f1.path())
        .arg("-@2:3")
        .arg(f2.path())
        .write_stdin("a\nb\nc\nd\ne\n")
        .assert()
        .success()
        .stdout("file1\nb\nc\nfile2\n");
}

#[test]
fn at_range_stdin_allows_options_afterward() {
    lat()
        .arg("-R")
        .arg("-@2:3")
        .arg("-n")
        .write_stdin("a\nb\nc\nd\ne\n")
        .assert()
        .success()
        .stdout("     2\tb\n     3\tc\n");
}

#[test]
fn at_range_stdin_conflicts_with_line_range() {
    lat_default()
        .args(["-r", "1", "-@2:3"])
        .write_stdin("a\nb\nc\n")
        .assert()
        .failure()
        .stderr(predicate::str::contains("-@RANGE cannot be combined"));
}

#[test]
fn at_range_conflicts_with_r() {
    let f = temp_file("a\n");
    lat()
        .args(["-R", "-r", "1"])
        .arg(f.path())
        .assert()
        .failure()
        .stderr(predicate::str::contains("cannot be used with"));
}

#[test]
fn at_range_literal_filename_with_at() {
    // If a file literally named "something@1:10" exists, treat as literal
    let dir = tempfile::tempdir().unwrap();
    let weird_name = dir.path().join("file@1:10");
    std::fs::write(&weird_name, "content\n").unwrap();
    lat()
        .arg("-R")
        .arg(&weird_name)
        .assert()
        .success()
        .stdout("content\n");
}

#[test]
fn at_range_existing_malformed_range_shaped_filename_is_literal() {
    let dir = tempfile::tempdir().unwrap();
    let weird_name = dir.path().join("file@10:2");
    std::fs::write(&weird_name, "content\n").unwrap();
    lat()
        .arg("-R")
        .arg(&weird_name)
        .assert()
        .success()
        .stdout("content\n");
}

#[test]
fn at_range_malformed_reversed_range_is_diagnosed() {
    let f = temp_file("a\nb\nc\n");
    let spec = format!("{}@10:2", f.path().display());
    lat()
        .arg("-R")
        .arg(spec)
        .assert()
        .failure()
        .stdout(predicate::str::is_empty())
        .stderr(predicate::str::contains("invalid line range '10:2'"))
        .stderr(predicate::str::contains(
            "range suffix must be @N, @START:END, @:END, or @START:",
        ));
}

#[test]
fn at_range_malformed_count_like_range_is_diagnosed() {
    lat()
        .arg("-R")
        .arg("/nonexistent@288:+130")
        .assert()
        .failure()
        .stderr(predicate::str::contains("invalid line range '288:+130'"))
        .stderr(predicate::str::contains(
            "range suffix must be @N, @START:END, @:END, or @START:",
        ));
}

#[test]
fn at_range_malformed_stdin_range_is_diagnosed() {
    lat()
        .arg("-R")
        .arg("-@1:+130")
        .write_stdin("a\nb\nc\n")
        .assert()
        .failure()
        .stderr(predicate::str::contains("invalid line range '1:+130'"))
        .stderr(predicate::str::contains(
            "range suffix must be @N, @START:END, @:END, or @START:",
        ));
}

#[test]
fn at_range_malformed_stacked_range_is_diagnosed() {
    let f = temp_file("a\nb\nc\n");
    let spec = format!("{}@1:2@4:3", f.path().display());
    lat()
        .arg("-R")
        .arg(spec)
        .assert()
        .failure()
        .stderr(predicate::str::contains("invalid line range '4:3'"));
}

#[test]
fn at_range_invalid_range_fallback() {
    // A suffix that does not look range-like remains part of the filename.
    lat()
        .arg("-R")
        .arg("/nonexistent@notarange")
        .assert()
        .failure()
        .stderr(
            predicate::str::contains("No such file")
                .or(predicate::str::contains("cannot find the file specified")),
        );
}

#[test]
fn at_range_with_heading() {
    let f = temp_file("a\nb\nc\n");
    let path = f.path().to_str().unwrap();
    lat()
        .args(["-R", "--heading={/}\\n"])
        .arg(format!("{path}@2"))
        .assert()
        .success()
        // Separator should show the filename, not the @range suffix
        .stdout(predicate::str::contains("b\n"));
}

// ===========================================================================
// Implicit "lat mode" defaults (when not using -C)
// ===========================================================================

#[test]
fn implicit_lat_mode_enables_ranges_headings_dirs_and_numbering() {
    let f = temp_file("a\nb\nc\nd\n");
    let path = f.path().to_str().unwrap();
    let basename = f.path().file_name().unwrap().to_str().unwrap();
    let out = lat_default().arg(format!("{path}@2:3")).output().unwrap();
    let stdout = String::from_utf8(out.stdout).unwrap();
    // implicit -n: line numbers present
    assert!(stdout.contains("     2\tb\n"), "expected numbered lines");
    assert!(stdout.contains("     3\tc\n"), "expected numbered lines");
    // default heading with filename present
    assert!(stdout.contains(basename), "expected file heading");
    // implicit -R parsing: only lines 2-3, not line 1 or 4
    assert!(!stdout.contains("\ta\n"), "line 1 should be filtered out");
    assert!(!stdout.contains("\td\n"), "line 4 should be filtered out");
}

// ===========================================================================
// -D, --dir (directory listing)
// ===========================================================================

#[test]
fn dir_mode_lists_entries() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("aaa.txt"), "").unwrap();
    std::fs::write(dir.path().join("bbb.txt"), "").unwrap();
    std::fs::create_dir(dir.path().join("ccc")).unwrap();
    lat()
        .arg("-D")
        .arg(dir.path())
        .assert()
        .success()
        .stderr(predicate::str::is_empty())
        .stdout("aaa.txt\nbbb.txt\nccc/\n");
}

#[test]
fn dir_mode_shows_symlink_suffix() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("file.txt");
    std::fs::write(&file, "").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(&file, dir.path().join("link")).unwrap();
    #[cfg(unix)]
    {
        lat()
            .arg("-D")
            .arg(dir.path())
            .assert()
            .success()
            .stdout(predicate::str::contains("file.txt\n"))
            .stdout(predicate::str::contains("link@\n"));
    }
}

#[test]
#[cfg(unix)]
fn dir_mode_shows_executable_suffix() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("script.sh");
    std::fs::write(&file, "#!/bin/sh\n").unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
    lat()
        .arg("-D")
        .arg(dir.path())
        .assert()
        .success()
        .stdout(predicate::str::contains("script.sh*\n"));
}

#[test]
#[cfg(unix)]
fn dir_mode_shows_fifo_suffix() {
    use std::process::Command;
    let dir = tempfile::tempdir().unwrap();
    let fifo = dir.path().join("pipe");
    Command::new("mkfifo").arg(&fifo).status().unwrap();
    lat()
        .arg("-D")
        .arg(dir.path())
        .assert()
        .success()
        .stdout(predicate::str::contains("pipe|\n"));
}

#[test]
fn dir_without_d_flag_errors() {
    let dir = tempfile::tempdir().unwrap();
    lat()
        .arg(dir.path())
        .assert()
        .failure()
        .stderr(predicate::str::contains("Is a directory"));
}

#[test]
fn implicit_lat_mode_implies_dir() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("hello.txt"), "").unwrap();
    lat_default()
        .arg(dir.path())
        .assert()
        .success()
        .stdout(predicate::str::contains("(1 shown / 1 total)"))
        .stdout(predicate::str::contains("hello.txt\n"));
}

#[test]
fn implicit_lat_mode_counts_empty_directory() {
    let dir = tempfile::tempdir().unwrap();
    lat_default()
        .arg(dir.path())
        .assert()
        .success()
        .stderr(predicate::str::is_empty())
        .stdout(predicate::str::contains("(0 shown / 0 total)"));
}

#[test]
fn dir_mode_at_range_warns_and_lists_all_entries() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.txt"), "").unwrap();
    std::fs::write(dir.path().join("b.txt"), "").unwrap();
    let dir_arg = format!("{}@1", dir.path().display());
    lat()
        .args(["-D", "-R"])
        .arg(&dir_arg)
        .assert()
        .success()
        .stderr(
            predicate::str::contains("lat: warning:").and(predicate::str::contains(
                "line ranges are ignored for directories",
            )),
        )
        .stdout("a.txt\nb.txt\n");
}

#[test]
fn dir_mode_global_range_warns_and_lists_all_entries() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.txt"), "").unwrap();
    std::fs::write(dir.path().join("b.txt"), "").unwrap();
    lat()
        .args(["-D", "-r", "1"])
        .arg(dir.path())
        .assert()
        .success()
        .stderr(predicate::str::contains(
            "line ranges are ignored for directories",
        ))
        .stdout("a.txt\nb.txt\n");
}

#[test]
fn implicit_dir_at_range_warning_reports_full_entry_count() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.txt"), "").unwrap();
    std::fs::write(dir.path().join("b.txt"), "").unwrap();
    let dir_arg = format!("{}@1", dir.path().display());
    lat_default()
        .arg(dir_arg)
        .assert()
        .success()
        .stderr(predicate::str::contains(
            "line ranges are ignored for directories",
        ))
        .stdout(predicate::str::contains("(2 shown / 2 total)"))
        .stdout(predicate::str::contains("a.txt\n"))
        .stdout(predicate::str::contains("b.txt\n"));
}

// --- Error reporting (--errors) ---

#[test]
fn error_banner_default_in_lat_mode() {
    lat_default()
        .arg("/nonexistent_file_abc123")
        .assert()
        .failure()
        .stdout(predicate::str::contains("error:"))
        .stdout(
            predicate::str::contains("No such file")
                .or(predicate::str::contains("cannot find the file specified")),
        )
        .stdout(predicate::str::contains("/nonexistent_file_abc123"))
        .stderr(predicate::str::is_empty());
}

#[test]
fn error_banner_appears_in_position() {
    let f1 = temp_file("first-content\n");
    let f2 = temp_file("second-content\n");
    let assert = lat_default()
        .arg(f1.path())
        .arg("/nonexistent_between_xyz")
        .arg(f2.path())
        .assert()
        .failure()
        .stderr(predicate::str::is_empty());
    let stdout = String::from_utf8_lossy(&assert.get_output().stdout).to_string();
    let first = stdout.find("first-content").unwrap();
    let error = stdout.find("error:").unwrap();
    let second = stdout.find("second-content").unwrap();
    assert!(
        first < error && error < second,
        "error banner not between files:\n{stdout}"
    );
}

#[test]
fn error_banner_exit_code_counts_errors() {
    lat_default()
        .arg("/nonexistent_one")
        .arg("/nonexistent_two")
        .assert()
        .code(2)
        .stderr(predicate::str::is_empty());
}

#[test]
fn errors_stderr_opt_out_in_lat_mode() {
    lat_default()
        .arg("--errors=stderr")
        .arg("/nonexistent_file_abc123")
        .assert()
        .failure()
        .stdout(predicate::str::is_empty())
        .stderr(
            predicate::str::contains("No such file")
                .or(predicate::str::contains("cannot find the file specified")),
        );
}

#[test]
fn errors_stderr_default_with_cat_mode_headings() {
    // -C is conformant even when headings are re-enabled with --heading
    lat()
        .arg("--heading")
        .arg("/nonexistent_file_abc123")
        .assert()
        .failure()
        .stdout(predicate::str::is_empty())
        .stderr(
            predicate::str::contains("No such file")
                .or(predicate::str::contains("cannot find the file specified")),
        );
}

#[test]
fn errors_banner_opt_in_with_cat_mode_headings() {
    let assert = lat()
        .args(["--heading", "--errors=banner"])
        .env("COLUMNS", "120")
        .arg("/nonexistent_file_abc123")
        .assert()
        .failure()
        .stderr(predicate::str::is_empty());
    let stdout = std::str::from_utf8(&assert.get_output().stdout).unwrap();
    let banner = stdout.lines().nth(1).unwrap();
    assert!(banner.starts_with("─── /nonexistent_file_abc123 (error: "));
    assert!(banner.ends_with(')'), "{banner}");
}

#[test]
fn errors_banner_without_headings_falls_back_to_stderr() {
    for flag in ["-C", "--no-heading"] {
        lat_default()
            .args([flag, "--errors=banner"])
            .arg("/nonexistent_file_abc123")
            .assert()
            .failure()
            .stdout(predicate::str::is_empty())
            .stderr(
                predicate::str::contains("No such file")
                    .or(predicate::str::contains("cannot find the file specified")),
            );
    }
}

#[test]
fn error_banner_directory_without_dir_mode() {
    let dir = tempfile::tempdir().unwrap();
    lat()
        .args(["--heading", "--errors=banner"])
        .arg(dir.path())
        .assert()
        .failure()
        .stdout(predicate::str::contains("Is a directory"))
        .stderr(predicate::str::is_empty());
}

#[test]
fn error_banner_missing_file_with_negative_range() {
    lat_default()
        .arg("/nonexistent_file_abc123@-5:")
        .assert()
        .failure()
        .stdout(predicate::str::contains("error:"))
        .stderr(predicate::str::is_empty());
}

// --- Multiple errors continue processing ---

#[test]
fn multiple_errors_continue() {
    let f = temp_file("ok\n");
    let dir = tempfile::tempdir().unwrap();
    lat()
        .arg("/nonexistent_aaa")
        .arg(dir.path())
        .arg(f.path())
        .assert()
        .failure()
        .stderr(
            predicate::str::contains("No such file")
                .or(predicate::str::contains("cannot find the file specified")),
        )
        .stderr(predicate::str::contains("Is a directory"))
        .stdout("ok\n");
}

// ===========================================================================
// Help behavior
// ===========================================================================

#[test]
fn long_help_is_always_full_help() {
    lat_default()
        .arg("--help")
        .assert()
        .success()
        .stdout(predicate::str::contains("LINE RANGES:"))
        .stdout(predicate::str::contains("PER-FILE RANGES (-R):"));
}

#[test]
fn short_help_is_summary_only() {
    lat_default()
        .arg("-h")
        .assert()
        .success()
        .stdout(predicate::str::contains("Usage:"))
        .stdout(predicate::str::contains("Options:"))
        .stdout(predicate::str::contains("-h, --help"))
        .stdout(predicate::str::contains("LINE RANGES:").not());
}

#[test]
fn short_help_plus_other_flags_shows_details_for_those_flags() {
    lat_default()
        .args(["-h", "-R"])
        .assert()
        .success()
        .stdout(predicate::str::contains("Options:"))
        .stdout(predicate::str::contains("-R, --at-range:"))
        .stdout(predicate::str::contains("Enable FILE@RANGE syntax"));
}

#[test]
fn short_help_plus_heading_accepts_bare_and_attached_flags() {
    lat_default()
        .args(["-h", "--heading={/}", "--heading", "--no-heading"])
        .assert()
        .success()
        .stdout(predicate::str::contains("--heading:"))
        .stdout(predicate::str::contains("--no-heading:"))
        .stdout(predicate::str::contains(
            "A bare --heading selects the built-in template.",
        ));
}

#[test]
fn short_help_plus_long_help_prefers_full_help() {
    lat_default()
        .args(["-h", "--help", "-R"])
        .assert()
        .success()
        .stdout(predicate::str::contains("LINE RANGES:"))
        .stdout(predicate::str::contains("PER-FILE RANGES (-R):"));
}
