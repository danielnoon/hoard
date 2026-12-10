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
