use std::sync::Arc;

use hoard_api::{
    Attachment, AttachmentRole, Choice, ChoiceId, CollectionId, Field, FieldId, Item,
    ItemCollection, ItemField, ItemId, ItemTag, Kind, Page, TagId, TagRef, Version,
};

use super::records::{self, DetailsValue, type_name};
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
fn each_built_in_and_custom_field_is_typed() {
    let client = crate::api::ApiClient::local(Arc::new(MemoryHttpClient::new()));
    let listed: Vec<_> = records::read(&item(), &client, &fields())
        .details
        .fields
        .into_iter()
        .map(|f| (f.key, f.name, f.value))
        .collect();
    let named = |key: &str, name: &str, value| (key.to_owned(), Some(name.to_owned()), value);
    let built = |key: &str, value| (key.to_owned(), None, value);
    assert_eq!(
        listed,
        vec![
            built(
                "artist",
                DetailsValue::Text {
                    value: "Ann".into()
                }
            ),
            built(
                "source",
                DetailsValue::Url {
                    value: "https://example.org/a".into()
                }
            ),
            built("rating", DetailsValue::Rating { value: 4 }),
            built("date", DetailsValue::Date { ms: 1_000 }),
            built(
                "added",
                DetailsValue::Moment {
                    ms: 2_000,
                    by: Some("Owner".into())
                }
            ),
            built(
                "changed",
                DetailsValue::Moment {
                    ms: 3_000,
                    by: None
                }
            ),
            named(
                "mood",
                "Mood",
                DetailsValue::Choice {
                    name: "calm".into()
                }
            ),
            named("weight", "Weight", DetailsValue::Number { value: 1.5 }),
            named("seen", "Seen", DetailsValue::YesNo { value: true }),
            named("shot", "Shot", DetailsValue::Date { ms: 77 }),
            named("note", "Note", DetailsValue::Text { value: "hi".into() }),
            named(
                "home",
                "Home",
                DetailsValue::Url {
                    value: "https://home".into()
                }
            ),
        ]
    );
}

#[test]
fn a_source_is_a_link_when_it_is_an_http_or_https_address_and_text_otherwise() {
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
            .value
    };
    let url = |value: &str| DetailsValue::Url {
        value: value.into(),
    };
    let text = |value: &str| DetailsValue::Text {
        value: value.into(),
    };
    assert_eq!(
        source_of("https://example.org/a"),
        url("https://example.org/a")
    );
    assert_eq!(source_of(" HTTP://Example.org "), url("HTTP://Example.org"));
    assert_eq!(source_of("Scanned artwork"), text("Scanned artwork"));
    assert_eq!(
        source_of("example.org/red-panda"),
        text("example.org/red-panda")
    );
}

#[test]
fn a_built_in_field_with_no_value_is_left_out_and_a_missing_custom_field_is_noticed() {
    let client = crate::api::ApiClient::local(Arc::new(MemoryHttpClient::new()));
    let mut bare = item();
    bare.artist = None;
    bare.source = None;
    bare.rating = None;
    bare.content_at = None;
    let keys: Vec<_> = records::read(&bare, &client, &[])
        .details
        .fields
        .into_iter()
        .map(|f| f.key)
        .collect();
    // Values of fields that could not be read are typed from their JSON, with no name.
    assert_eq!(
        keys,
        [
            "added", "changed", "mood", "weight", "seen", "shot", "note", "home"
        ]
    );
    let listed = records::read(&bare, &client, &[]).details.fields;
    assert!(listed[2..].iter().all(|f| f.name.is_none()));
    assert_eq!(
        listed[2].value,
        DetailsValue::Text {
            value: "calm".into()
        }
    );
    assert_eq!(listed[3].value, DetailsValue::Number { value: 1.5 });
    assert_eq!(listed[4].value, DetailsValue::YesNo { value: true });
    assert_eq!(listed[5].value, DetailsValue::Number { value: 77.0 });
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
