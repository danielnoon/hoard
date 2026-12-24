use std::sync::Arc;

use hoard_api::{
    Attachment, AttachmentRole, Choice, ChoiceId, CollectionId, Field, FieldId, Item,
    ItemCollection, ItemField, ItemId, ItemTag, Kind, Page, TagId, TagRef, Version,
};

use super::records::{self, DetailsField, DetailsValue, FieldKind, type_name};
use crate::http::testing::MemoryHttpClient;

#[test]
fn a_type_is_named_from_its_media_type_then_from_its_files_extension() {
    assert_eq!(type_name(Some("image/png"), None).as_deref(), Some("PNG"));
    assert_eq!(
        type_name(Some("Video/MP4; codecs=avc1"), Some("a.mov")).as_deref(),
        Some("MP4")
    );
    assert_eq!(
        type_name(Some("video/x-matroska"), None).as_deref(),
        Some("Matroska")
    );
    // A media type the table does not know falls to the extension.
    assert_eq!(
        type_name(Some("application/x-unheard"), Some("scan.tar.gz")).as_deref(),
        Some("GZ")
    );
    assert_eq!(type_name(None, Some("clip.webm")).as_deref(), Some("WEBM"));
    assert_eq!(type_name(None, Some("README")), None);
    assert_eq!(type_name(None, Some(".hidden")), None);
    assert_eq!(type_name(None, None), None);
}

fn id() -> ItemId {
    ItemId::new_v7(1, [0; 10])
}

fn version(blob: &str, is_default: bool) -> Version {
    Version {
        id: 1,
        blob: blob.into(),
        size: 2048,
        is_default,
        file_name: Some("a.png".into()),
        media_type: Some("image/png".into()),
        kind: Kind::Image,
        width: Some(640),
        height: Some(480),
        duration_ms: None,
        original: false,
    }
}

fn attachment(role: AttachmentRole, blob: &str, file_name: &str) -> Attachment {
    Attachment {
        id: 1,
        role,
        blob: blob.into(),
        size: 10,
        file_name: Some(file_name.into()),
        media_type: None,
    }
}

fn item() -> Item {
    Item {
        id: id(),
        kind: Kind::Image,
        page_count: 2,
        title: Some("A title".into()),
        description: Some("About it".into()),
        artist: Some("Ann".into()),
        album: Some("Tides".into()),
        source: Some("https://example.org/a".into()),
        rating: Some(4),
        content_at: Some(1_000),
        inbox: false,
        sensitive: false,
        processing: false,
        trashed_at: None,
        added_at: 2_000,
        added_by: Some(1),
        added_by_name: Some("Owner".into()),
        changed_at: 3_000,
        changed_by: None,
        changed_by_name: None,
        tags: vec![ItemTag {
            id: TagId(2),
            name: "ink".into(),
            path: vec![TagRef {
                id: TagId(1),
                name: "art".into(),
            }],
        }],
        collections: vec![ItemCollection {
            id: CollectionId(3),
            name: "Inner".into(),
            path: vec![],
        }],
        fields: vec![
            ItemField {
                key: "mood".into(),
                value: hoard_api::FieldValue::Text("calm".into()),
            },
            ItemField {
                key: "weight".into(),
                value: hoard_api::FieldValue::Number(1.5),
            },
            ItemField {
                key: "seen".into(),
                value: hoard_api::FieldValue::Bool(true),
            },
            ItemField {
                key: "shot".into(),
                value: hoard_api::FieldValue::Integer(77),
            },
            ItemField {
                key: "note".into(),
                value: hoard_api::FieldValue::Text("hi".into()),
            },
            ItemField {
                key: "home".into(),
                value: hoard_api::FieldValue::Text("https://home".into()),
            },
        ],
        pages: vec![
            Page {
                position: 0,
                versions: vec![version("b3:other", false), version("b3:first", true)],
            },
            Page {
                position: 1,
                versions: vec![version("b3:second", true)],
            },
        ],
        attachments: vec![
            attachment(AttachmentRole::Subtitles, "b3:sub1", "en.srt"),
            attachment(AttachmentRole::Cover, "b3:cover", "cover.jpg"),
            attachment(AttachmentRole::Subtitles, "b3:sub2", "fr.srt"),
        ],
    }
}

fn field(key: &str, name: &str, r#type: hoard_api::FieldType) -> Field {
    Field {
        id: FieldId(1),
        key: key.into(),
        name: name.into(),
        r#type,
        choices: if r#type == hoard_api::FieldType::Choice {
            vec![Choice {
                id: ChoiceId(1),
                name: "calm".into(),
            }]
        } else {
            vec![]
        },
    }
}

fn fields() -> Vec<Field> {
    use hoard_api::FieldType::*;
    vec![
        field("mood", "Mood", Choice),
        field("weight", "Weight", Number),
        field("seen", "Seen", YesNo),
        field("shot", "Shot", Date),
        field("note", "Note", Text),
        field("home", "Home", Url),
    ]
}

#[test]
fn an_item_becomes_the_viewers_file_attachments_and_details() {
    let client = crate::api::ApiClient::local(Arc::new(MemoryHttpClient::new()));
    let read = records::read(&item(), &client, &fields());

    let file = read.file.expect("a file");
    assert_eq!(file.request, client.file_request(id(), "b3:first"));
    assert_eq!(file.type_name.as_deref(), Some("PNG"));
    assert_eq!(
        (file.size, file.width, file.height),
        (2048, Some(640), Some(480))
    );
    let urls: Vec<_> = read.subtitles.iter().map(|a| a.file_name.clone()).collect();
    assert_eq!(urls, [Some("en.srt".into()), Some("fr.srt".into())]);
    assert_eq!(
        read.subtitles[0].request,
        client.file_request(id(), "b3:sub1")
    );
    assert_eq!(
        read.cover.expect("a cover").request,
        client.file_request(id(), "b3:cover")
    );

    let files = read.details.files;
    assert_eq!((files.pages, files.versions, files.attachments), (2, 3, 3));
    assert_eq!(files.type_name.as_deref(), Some("PNG"));
    assert_eq!(read.details.tags[0].path[0].name, "art");
    assert_eq!(read.details.collections[0].name, "Inner");
}

#[test]
fn every_field_is_listed_typed_in_order_with_what_an_editor_needs() {
    let client = crate::api::ApiClient::local(Arc::new(MemoryHttpClient::new()));
    let mut fields = fields();
    fields.push(field("unset", "Unset", hoard_api::FieldType::Text));
    let listed = records::read(&item(), &client, &fields).details.fields;
    let keys: Vec<_> = listed.iter().map(|f| f.key.as_str()).collect();
    assert_eq!(
        keys,
        [
            "rating", "artist", "album", "source", "date", "mood", "weight", "seen", "shot", "note",
            "home", "unset", "added", "changed"
        ]
    );
    let by = |key: &str| listed.iter().find(|f| f.key == key).unwrap().clone();
    let built = |key: &str, kind, value, editable| DetailsField {
        key: key.into(),
        name: None,
        kind,
        value,
        editable,
        choices: vec![],
        link: None,
    };
    assert_eq!(
        by("rating"),
        built(
            "rating",
            FieldKind::Rating,
            Some(DetailsValue::Rating { value: 4 }),
            true
        )
    );
    assert_eq!(
        by("artist"),
        built(
            "artist",
            FieldKind::Text,
            Some(DetailsValue::Text {
                value: "Ann".into()
            }),
            true
        )
    );
    assert_eq!(
        by("album"),
        built(
            "album",
            FieldKind::Text,
            Some(DetailsValue::Text {
                value: "Tides".into()
            }),
            true
        )
    );
    // The source is text, a link when it is a web address.
    let source = by("source");
    assert_eq!(source.kind, FieldKind::Text);
    assert_eq!(
        source.value,
        Some(DetailsValue::Text {
            value: "https://example.org/a".into()
        })
    );
    assert_eq!(source.link.as_deref(), Some("https://example.org/a"));
    assert_eq!(
        by("date"),
        built(
            "date",
            FieldKind::Date,
            Some(DetailsValue::Date { ms: 1_000 }),
            true
        )
    );
    assert_eq!(
        by("added"),
        built(
            "added",
            FieldKind::Moment,
            Some(DetailsValue::Moment {
                ms: 2_000,
                by: Some("Owner".into())
            }),
            false
        )
    );
    assert_eq!(
        by("changed").value,
        Some(DetailsValue::Moment {
            ms: 3_000,
            by: None
        })
    );
    let mood = by("mood");
    assert_eq!(
        (mood.name.as_deref(), mood.kind, mood.editable),
        (Some("Mood"), FieldKind::Choice, true)
    );
    assert_eq!(mood.choices, ["calm"]);
    assert_eq!(
        mood.value,
        Some(DetailsValue::Choice {
            name: "calm".into()
        })
    );
    assert_eq!(
        by("weight").value,
        Some(DetailsValue::Number { value: 1.5 })
    );
    assert_eq!(by("seen").value, Some(DetailsValue::YesNo { value: true }));
    assert_eq!(by("shot").value, Some(DetailsValue::Date { ms: 77 }));
    assert_eq!(
        by("note").value,
        Some(DetailsValue::Text { value: "hi".into() })
    );
    let home = by("home");
    assert_eq!(home.kind, FieldKind::Url);
    assert_eq!(home.link.as_deref(), Some("https://home"));
    let unset = by("unset");
    assert_eq!((unset.value, unset.editable), (None, true));
}

#[test]
fn a_source_or_web_address_links_by_the_scheme_rule() {
    let client = crate::api::ApiClient::local(Arc::new(MemoryHttpClient::new()));
    let source_of = |text: &str| {
        let mut one = item();
        one.source = Some(text.into());
        records::read(&one, &client, &[])
            .details
            .fields
            .into_iter()
            .find(|f| f.key == "source")
            .unwrap()
    };
    let link = |text: &str| source_of(text).link;
    assert_eq!(link("https://x.org").as_deref(), Some("https://x.org"));
    assert_eq!(
        link(" HTTP://Example.org ").as_deref(),
        Some("HTTP://Example.org")
    );
    assert_eq!(link("x.org/a").as_deref(), Some("https://x.org/a"));
    assert_eq!(link("Scanned artwork"), None);
    assert_eq!(
        source_of("Scanned artwork").value,
        Some(DetailsValue::Text {
            value: "Scanned artwork".into()
        })
    );
    let mut one = item();
    one.fields[5].value = hoard_api::FieldValue::Text("https://example.org".into());
    let home = records::read(&one, &client, &fields())
        .details
        .fields
        .into_iter()
        .find(|f| f.key == "home")
        .unwrap();
    assert_eq!(home.link.as_deref(), Some("https://example.org"));
}

#[test]
fn values_of_fields_not_read_are_typed_from_their_json_and_cannot_be_edited() {
    let client = crate::api::ApiClient::local(Arc::new(MemoryHttpClient::new()));
    let mut bare = item();
    bare.artist = None;
    bare.album = None;
    bare.source = None;
    bare.rating = None;
    bare.content_at = None;
    let listed = records::read(&bare, &client, &[]).details.fields;
    let keys: Vec<_> = listed.iter().map(|f| f.key.as_str()).collect();
    assert_eq!(
        keys,
        [
            "rating", "artist", "album", "source", "date", "mood", "weight", "seen", "shot", "note",
            "home", "added", "changed"
        ]
    );
    assert!(listed[..5].iter().all(|f| f.value.is_none() && f.editable));
    let custom = &listed[5..11];
    assert!(custom.iter().all(|f| f.name.is_none() && !f.editable));
    assert_eq!(
        custom[0].value,
        Some(DetailsValue::Text {
            value: "calm".into()
        })
    );
    assert_eq!(custom[1].value, Some(DetailsValue::Number { value: 1.5 }));
    assert_eq!(custom[2].value, Some(DetailsValue::YesNo { value: true }));
    assert_eq!(custom[3].value, Some(DetailsValue::Number { value: 77.0 }));
    assert!(!listed[10].editable && !listed[11].editable);
    assert!(records::lacks_a_field(&bare, &[]));
    assert!(!records::lacks_a_field(&bare, &fields()));
}

#[test]
fn an_item_from_a_server_that_sends_no_paths_is_read() {
    let mut value = serde_json::to_value(item()).unwrap();
    for tag in value["tags"].as_array_mut().unwrap() {
        tag.as_object_mut().unwrap().remove("path");
    }
    for collection in value["collections"].as_array_mut().unwrap() {
        collection.as_object_mut().unwrap().remove("path");
    }
    let read: Item = serde_json::from_value(value).expect("an item without paths");
    assert!(read.tags[0].path.is_empty() && read.collections[0].path.is_empty());
}

#[test]
fn the_convertible_formats_are_named() {
    for (media_type, name) in [
        ("image/jxl", "JPEG XL"),
        ("image/heif-sequence", "HEIF"),
        ("image/vnd.microsoft.icon", "ICO"),
        ("image/heic", "HEIC"),
        ("image/tiff", "TIFF"),
        ("video/x-matroska", "Matroska"),
    ] {
        assert_eq!(
            type_name(Some(media_type), None).as_deref(),
            Some(name),
            "{media_type}"
        );
    }
}

#[test]
fn an_original_is_carried_beside_the_file_and_not_counted_as_a_version() {
    let client = crate::api::ApiClient::local(Arc::new(MemoryHttpClient::new()));
    let mut item = item();
    let mut original = version("b3:original", false);
    original.original = true;
    original.size = 9000;
    original.file_name = Some("a.jxl".into());
    original.media_type = Some("image/jxl".into());
    item.pages[0].versions.push(original);
    let read = records::read(&item, &client, &fields());

    assert_eq!(
        read.file.expect("a file").request,
        client.file_request(id(), "b3:first")
    );
    assert_eq!(
        read.original,
        Some(records::ViewerOriginal {
            request: client.file_request(id(), "b3:original"),
            file_name: Some("a.jxl".into()),
            media_type: Some("image/jxl".into()),
            type_name: Some("JPEG XL".into()),
            size: 9000,
        })
    );
    let files = read.details.files;
    assert_eq!(files.versions, 3);
    assert_eq!(
        files.original,
        Some(records::DetailsOriginal {
            type_name: Some("JPEG XL".into()),
            size: 9000,
        })
    );
}

#[test]
fn an_item_with_no_original_on_its_first_page_has_none() {
    let client = crate::api::ApiClient::local(Arc::new(MemoryHttpClient::new()));
    let mut item = item();
    // An original on another page is not the item's.
    let mut original = version("b3:original", false);
    original.original = true;
    item.pages[1].versions.push(original);
    let read = records::read(&item, &client, &fields());
    assert_eq!(read.original, None);
    assert_eq!(read.details.files.original, None);
    assert_eq!(read.details.files.versions, 3);
}

#[test]
fn a_convertible_format_with_no_media_type_is_named_from_its_extension() {
    // The probe gives a JPEG XL file no media type.
    assert_eq!(
        type_name(None, Some("photo.jxl")).as_deref(),
        Some("JPEG XL")
    );
    assert_eq!(type_name(None, Some("scan.TIF")).as_deref(), Some("TIFF"));
    assert_eq!(type_name(None, Some("shot.hif")).as_deref(), Some("HEIF"));
    assert_eq!(type_name(None, Some("shot.heic")).as_deref(), Some("HEIC"));
}

mod check {
    use hoard_api::{FieldType, FieldValue, ItemFieldSet, ItemFieldsChange};

    use super::super::edit::{ValueProblem, change_for, check_tag_name, link_of};
    use super::super::records::DetailsValue;
    use super::{field, fields};

    fn text(value: &str) -> DetailsValue {
        DetailsValue::Text {
            value: value.into(),
        }
    }

    fn url(value: &str) -> DetailsValue {
        DetailsValue::Url {
            value: value.into(),
        }
    }

    fn sets(key: &str, value: FieldValue) -> ItemFieldsChange {
        ItemFieldsChange {
            set: vec![ItemFieldSet {
                key: key.into(),
                value,
            }],
            clear: vec![],
        }
    }

    fn clears(key: &str) -> ItemFieldsChange {
        ItemFieldsChange {
            set: vec![],
            clear: vec![key.into()],
        }
    }

    fn problem(key: &str, value: DetailsValue) -> ValueProblem {
        change_for(key, Some(value), &fields()).expect_err("refused")
    }

    #[test]
    fn a_tag_name_is_trimmed_and_checked() {
        assert_eq!(check_tag_name("  ink "), Ok("ink".to_owned()));
        assert_eq!(check_tag_name("   "), Err(ValueProblem::Empty));
        assert_eq!(check_tag_name(&"é".repeat(128)), Ok("é".repeat(128)));
        assert_eq!(check_tag_name(&"x".repeat(129)), Err(ValueProblem::TooLong));
        assert_eq!(
            check_tag_name("a\u{7}b"),
            Err(ValueProblem::ControlCharacter)
        );
        // A tag's name may hold a slash, unlike a collection's.
        assert_eq!(check_tag_name("a/b"), Ok("a/b".to_owned()));
    }

    #[test]
    fn a_web_address_is_too_long_past_2048_characters() {
        let long = format!("https://{}", "a".repeat(2049 - 8));
        assert_eq!(long.chars().count(), 2049);
        assert_eq!(problem("home", url(&long)), ValueProblem::TooLong);
        let longest = format!("https://{}", "a".repeat(2048 - 8));
        assert!(change_for("home", Some(url(&longest)), &fields()).is_ok());
    }

    #[test]
    fn what_is_no_web_address_is_refused() {
        assert_eq!(
            problem("home", url("not a url")),
            ValueProblem::NotAWebAddress
        );
        assert_eq!(
            problem("home", url("example")),
            ValueProblem::NotAWebAddress
        );
        assert_eq!(
            problem("home", url("a b.com")),
            ValueProblem::NotAWebAddress
        );
    }

    #[test]
    fn a_web_address_with_its_scheme_left_off_is_sent_with_https() {
        assert_eq!(
            change_for("home", Some(url(" example.com/a ")), &fields()),
            Ok(sets(
                "home",
                FieldValue::Text("https://example.com/a".into())
            ))
        );
        assert_eq!(
            change_for("home", Some(url("mailto:a@example.org")), &fields()),
            Ok(sets(
                "home",
                FieldValue::Text("mailto:a@example.org".into())
            ))
        );
    }

    #[test]
    fn a_number_that_is_not_finite_is_refused() {
        let number = |value| DetailsValue::Number { value };
        assert_eq!(
            problem("weight", number(f64::NAN)),
            ValueProblem::NotANumber
        );
        assert_eq!(
            problem("weight", number(f64::INFINITY)),
            ValueProblem::NotANumber
        );
        assert_eq!(
            change_for("weight", Some(number(2.5)), &fields()),
            Ok(sets("weight", FieldValue::Number(2.5)))
        );
    }

    #[test]
    fn a_rating_is_from_1_to_5() {
        let rating = |value| DetailsValue::Rating { value };
        assert_eq!(problem("rating", rating(0)), ValueProblem::OutOfRange);
        assert_eq!(problem("rating", rating(6)), ValueProblem::OutOfRange);
        assert_eq!(
            change_for("rating", Some(rating(5)), &fields()),
            Ok(sets("rating", FieldValue::Integer(5)))
        );
    }

    #[test]
    fn a_choice_a_type_or_a_key_the_field_does_not_take_is_the_wrong_type() {
        let choice = |name: &str| DetailsValue::Choice { name: name.into() };
        assert_eq!(problem("mood", choice("Stormy")), ValueProblem::WrongType);
        assert_eq!(
            change_for("mood", Some(choice("CALM")), &fields()),
            Ok(sets("mood", FieldValue::Text("calm".into())))
        );
        assert_eq!(problem("weight", text("heavy")), ValueProblem::WrongType);
        assert_eq!(problem("rating", text("4")), ValueProblem::WrongType);
        assert_eq!(
            problem("added", DetailsValue::Date { ms: 1 }),
            ValueProblem::WrongType
        );
        assert_eq!(
            change_for("added", None, &fields()),
            Err(ValueProblem::WrongType)
        );
        assert_eq!(problem("nothing", text("x")), ValueProblem::WrongType);
        // A custom key is no field that can be edited until the fields are read.
        assert_eq!(
            change_for("note", Some(text("hi")), &[]),
            Err(ValueProblem::WrongType)
        );
    }

    #[test]
    fn text_is_trimmed_and_blank_text_clears() {
        assert_eq!(
            change_for("title", Some(text("  A cat ")), &fields()),
            Ok(sets("title", FieldValue::Text("A cat".into())))
        );
        assert_eq!(
            change_for("description", Some(text(" \n ")), &fields()),
            Ok(clears("description"))
        );
        assert_eq!(
            change_for("home", Some(url("  ")), &fields()),
            Ok(clears("home"))
        );
        assert_eq!(
            change_for("Note", Some(text("hi")), &fields()),
            Ok(sets("note", FieldValue::Text("hi".into())))
        );
        // The source is any text.
        assert_eq!(
            change_for("source", Some(text("Scanned artwork")), &fields()),
            Ok(sets("source", FieldValue::Text("Scanned artwork".into())))
        );
        assert_eq!(change_for("artist", None, &fields()), Ok(clears("artist")));
        assert_eq!(
            change_for("Album", Some(text(" Tides ")), &fields()),
            Ok(sets("album", FieldValue::Text("Tides".into())))
        );
        assert_eq!(
            change_for("date", Some(DetailsValue::Date { ms: 7 }), &fields()),
            Ok(sets("date", FieldValue::Integer(7)))
        );
        assert_eq!(
            change_for(
                "seen",
                Some(DetailsValue::YesNo { value: false }),
                &[field("seen", "Seen", FieldType::YesNo)]
            ),
            Ok(sets("seen", FieldValue::Bool(false)))
        );
    }

    #[test]
    fn a_link_is_an_http_address_or_one_with_its_scheme_left_off() {
        assert_eq!(link_of("https://x.org").as_deref(), Some("https://x.org"));
        assert_eq!(
            link_of(" HTTP://Example.org ").as_deref(),
            Some("HTTP://Example.org")
        );
        assert_eq!(link_of("x.org/a").as_deref(), Some("https://x.org/a"));
        assert_eq!(
            link_of("example.org/red-panda?x#y").as_deref(),
            Some("https://example.org/red-panda?x#y")
        );
        assert_eq!(link_of("Scanned artwork"), None);
        assert_eq!(link_of("example"), None);
        assert_eq!(link_of("a b.com"), None);
        assert_eq!(link_of("x.o"), None);
        assert_eq!(link_of("x.org1"), None);
        assert_eq!(link_of("ftp://x.org"), None);
        assert_eq!(link_of("javascript:alert(1)"), None);
        assert_eq!(link_of("https://"), None);
    }
}

#[test]
fn the_thumbnail_is_of_the_default_version_that_is_not_the_first() {
    let client = crate::api::ApiClient::local(Arc::new(MemoryHttpClient::new()));
    let read = records::read(&item(), &client, &fields());
    assert_eq!(
        read.thumbnail,
        Some(crate::grid::Thumbnails::of(&client, id(), "b3:first"))
    );
}
