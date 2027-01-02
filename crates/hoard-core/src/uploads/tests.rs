use super::*;

#[test]
fn base64_matches_rfc_4648() {
    for (plain, coded) in [
        ("", ""),
        ("f", "Zg=="),
        ("fo", "Zm8="),
        ("foo", "Zm9v"),
        ("foob", "Zm9vYg=="),
        ("fooba", "Zm9vYmE="),
        ("foobar", "Zm9vYmFy"),
    ] {
        assert_eq!(base64(plain.as_bytes()), coded, "{plain:?}");
    }
}

#[test]
fn an_upload_id_is_32_lowercase_hex_characters() {
    let good = "0123456789abcdef0123456789abcdef";
    assert_eq!(UploadId::parse(good).unwrap().as_str(), good);
    assert_eq!(UploadId::parse(good).unwrap().to_string(), good);
    for bad in [
        "",
        "0123456789abcdef0123456789abcde",
        "0123456789abcdef0123456789abcdef0",
        "0123456789ABCDEF0123456789abcdef",
        "0123456789abcdef0123456789abcdeg",
    ] {
        assert!(UploadId::parse(bad).is_none(), "{bad:?}");
    }
}

#[test]
fn metadata_is_base64_of_utf8_and_left_out_when_none() {
    assert_eq!(UploadMetadata::default().header(), None);
    let metadata = UploadMetadata {
        filename: Some("café 1.jpg".into()),
        filetype: None,
    };
    assert_eq!(metadata.header().unwrap(), "filename Y2Fmw6kgMS5qcGc=");
    let both = UploadMetadata {
        filename: Some("a".into()),
        filetype: Some("b".into()),
    };
    assert_eq!(both.header().unwrap(), "filename YQ==,filetype Yg==");
}

#[tokio::test]
async fn a_file_source_reads_from_an_offset_and_stops_at_the_end() {
    let dir = std::env::temp_dir().join(format!("hoard-source-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("some name.bin");
    std::fs::write(&path, b"0123456789").unwrap();
    let source = FileSource::open(&path).unwrap();
    assert_eq!(source.length(), 10);
    assert_eq!(source.file_name().as_deref(), Some("some name.bin"));
    assert_eq!(source.read(2, 4).await.unwrap(), b"2345");
    assert_eq!(source.read(8, 4).await.unwrap(), b"89");
    assert_eq!(source.read(10, 4).await.unwrap(), b"");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn clamped_settings_are_usable_whatever_they_were_given() {
    let odd = UploadSettings {
        chunk: 0,
        first_wait: Duration::ZERO,
        longest_wait: Duration::ZERO,
        tries: 0,
    }
    .clamped();
    assert_eq!(odd.chunk, 1);
    assert_eq!(odd.tries, 1);
    assert_eq!(odd.first_wait, Duration::from_millis(10));
    assert!(odd.longest_wait >= odd.first_wait);
    let huge = UploadSettings {
        chunk: 10,
        first_wait: Duration::from_secs(u64::MAX / 4),
        longest_wait: Duration::from_secs(u64::MAX / 4),
        tries: 3,
    }
    .clamped();
    assert_eq!(huge.first_wait, Duration::from_secs(3600));
    assert_eq!(huge.longest_wait, Duration::from_secs(3600));
    let fine = UploadSettings::default();
    assert_eq!(fine.clamped(), fine);
}

fn refused(status: u16, code: hoard_api::ErrorCode) -> ClientError {
    ClientError::Refused {
        status,
        code,
        message: String::new(),
        mistakes: Vec::new(),
        collection: None,
        tag: None,
    }
}

#[test]
fn a_408_and_a_429_may_pass() {
    for status in [408, 429, 500, 503] {
        assert!(
            matches!(
                classify(&refused(status, hoard_api::ErrorCode::Unknown)),
                Failure::Passing
            ),
            "{status}"
        );
    }
    assert!(matches!(
        classify(&refused(404, hoard_api::ErrorCode::Unknown)),
        Failure::Gone
    ));
    assert!(matches!(
        classify(&refused(400, hoard_api::ErrorCode::Unknown)),
        Failure::Ending
    ));
}

#[tokio::test]
async fn a_file_source_refuses_a_file_changed_after_it_was_opened() {
    let dir = std::env::temp_dir().join(format!("hoard-source-changed-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("a.bin");
    std::fs::write(&path, b"0123456789").unwrap();
    let source = FileSource::open(&path).unwrap();
    assert_eq!(source.read(0, 4).await.unwrap(), b"0123");
    // The same length and other bytes, a later modification time set outright so the
    // test does not depend on the clock's resolution.
    std::fs::write(&path, b"abcdefghij").unwrap();
    let file = std::fs::File::options().write(true).open(&path).unwrap();
    file.set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000))
        .unwrap();
    drop(file);
    let error = source.read(4, 4).await.unwrap_err();
    assert!(error.to_string().contains("changed"), "{error}");
    std::fs::remove_dir_all(&dir).unwrap();
}
