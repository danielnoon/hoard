package dev.beaw.hoard.ui.viewer

import dev.beaw.hoard.core.Details
import dev.beaw.hoard.core.DetailsCollection
import dev.beaw.hoard.core.DetailsField
import dev.beaw.hoard.core.DetailsFiles
import dev.beaw.hoard.core.DetailsOriginal
import dev.beaw.hoard.core.DetailsTag
import dev.beaw.hoard.core.DetailsValue
import dev.beaw.hoard.core.FieldKind
import dev.beaw.hoard.core.GridFailure
import dev.beaw.hoard.core.ItemKind
import dev.beaw.hoard.core.PathStep
import dev.beaw.hoard.core.ViewerState
import dev.beaw.hoard.core.ViewerStatus
import java.util.Locale
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** The details' rows and states (docs/design/android-screens.md, "Details"), on numbers and fakes: no clock, no Android. */
class DetailsTest {
    /** The English the catalog gives, with the numbers as plain digits. */
    private object English : DetailsFormat {
        override fun label(label: DetailsLabel) = label.name
        override fun date(ms: Long) = "2 Dec 2026"
        override fun moment(date: String, by: String) = "$date, $by"
        override fun kindAndType(kind: String, type: String) = "$kind, $type"
        override fun typeAndSize(type: String, size: String) = "$type, $size"
        override fun kindName(kind: ItemKind) = when (kind) {
            ItemKind.IMAGE -> "Image"
            ItemKind.ANIMATION -> "Animation"
            ItemKind.VIDEO -> "Video"
            ItemKind.AUDIO -> "Sound"
            ItemKind.OTHER -> "File"
        }
        override fun dimensions(width: Long, height: Long) = "$width × $height"
        override fun size(bytes: Long) = String.format(Locale.ROOT, "%.1f MB", bytes / 1e6)
        override fun dimensionsAndSize(dimensions: String, size: String) = "$dimensions, $size"
        override fun number(value: Double) = value.toLong().toString()
        override fun yes() = "Yes"
        override fun no() = "No"
    }

    private fun files(
        kind: ItemKind = ItemKind.IMAGE,
        type: String? = "PNG",
        width: UInt? = 2480u,
        height: UInt? = 3508u,
        duration: ULong? = null,
        pages: UInt = 1u,
        versions: UInt = 1u,
        attachments: UInt = 0u,
        original: DetailsOriginal? = null,
    ) = DetailsFiles(kind, type, 2_400_000uL, width, height, duration, pages, versions, attachments, original)

    private fun details(
        title: String? = null,
        description: String? = null,
        tags: List<DetailsTag> = emptyList(),
        collections: List<DetailsCollection> = emptyList(),
        fields: List<DetailsField> = emptyList(),
        files: DetailsFiles = files(),
    ) = Details(title, description, tags, collections, fields, files)

    private fun sections(d: Details) = detailsSections(d, English)

    /** A field as the core lists it; [link] is the address the core gives its value. */
    private fun field(key: String, name: String?, value: DetailsValue?, link: String? = null) =
        DetailsField(key, name, FieldKind.TEXT, value, true, emptyList(), link)

    private fun fieldRows(fields: List<DetailsField>) =
        (sections(details(fields = fields)).single { it is DetailsSection.Fields } as DetailsSection.Fields).rows

    @Test
    fun an_item_with_nothing_else_has_only_its_file_section() {
        val s = sections(details())
        assertEquals(1, s.size)
        assertTrue(s.single() is DetailsSection.File)
    }

    @Test
    fun the_heading_has_the_title_and_the_description_and_leaves_out_a_part_the_item_lacks() {
        assertEquals(DetailsSection.Heading("Hands", "Study"), sections(details("Hands", "Study")).first())
        assertEquals(DetailsSection.Heading("Hands", null), sections(details("Hands", null)).first())
        assertEquals(DetailsSection.Heading(null, "Study"), sections(details(null, "Study")).first())
        assertEquals(DetailsSection.Heading("Hands", null), sections(details("Hands", "  ")).first())
        assertTrue(sections(details("", "")).none { it is DetailsSection.Heading })
    }

    @Test
    fun a_chip_has_its_id_name_kind_and_the_whole_path() {
        val tag = DetailsTag(7, "Anatomy", listOf(PathStep(1, "Reference")))
        val collection = DetailsCollection(9, "Hands", listOf(PathStep(2, "Reference"), PathStep(3, "Anatomy")))
        val s = sections(details(tags = listOf(tag), collections = listOf(collection)))
        assertEquals(
            DetailsSection.Tags(listOf(DetailsChip(7, "Anatomy", ChipKind.Tag, "Reference › Anatomy"))),
            s[0],
        )
        assertEquals(
            DetailsSection.Collections(listOf(DetailsChip(9, "Hands", ChipKind.Collection, "Reference › Anatomy › Hands"))),
            s[1],
        )
        // At the top level the path is the name.
        assertEquals("Top", pathText(emptyList(), "Top"))
    }

    @Test
    fun built_in_fields_are_named_from_the_catalog_and_custom_ones_by_their_name_or_key() {
        val fields = listOf(
            field("artist", null, DetailsValue.Text("Ann")),
            field("album", null, DetailsValue.Text("Tides")),
            field("source", null, DetailsValue.Text("https://example.org/a"), "https://example.org/a"),
            field("rating", null, DetailsValue.Rating(4u)),
            field("date", null, DetailsValue.Date(0L)),
            field("added", null, DetailsValue.Moment(0L, "Daniel")),
            field("changed", null, DetailsValue.Moment(0L, null)),
            field("f1", "Pose", DetailsValue.Choice("Seated")),
            field("f2", "Pages read", DetailsValue.Number(12.0)),
            field("f3", "Signed", DetailsValue.YesNo(true)),
            field("f4", "Unsigned", DetailsValue.YesNo(false)),
            field("f5", null, DetailsValue.Text("loose")),
            // A field the item has no value for is left out.
            field("f6", "Empty", null),
        )
        val rows = (sections(details(fields = fields)).single { it is DetailsSection.Fields } as DetailsSection.Fields).rows
        assertEquals(
            listOf(
                DetailsRow("Artist", RowValue.Text("Ann")),
                DetailsRow("Album", RowValue.Text("Tides")),
                DetailsRow("Source", RowValue.Url("https://example.org/a", "https://example.org/a")),
                DetailsRow("Rating", RowValue.Stars(4)),
                DetailsRow("Created", RowValue.Text("2 Dec 2026")),
                DetailsRow("Added", RowValue.Text("2 Dec 2026, Daniel")),
                // A user who is gone leaves the date alone.
                DetailsRow("Changed", RowValue.Text("2 Dec 2026")),
                DetailsRow("Pose", RowValue.Text("Seated")),
                DetailsRow("Pages read", RowValue.Text("12")),
                DetailsRow("Signed", RowValue.Text("Yes")),
                DetailsRow("Unsigned", RowValue.Text("No")),
                DetailsRow("f5", RowValue.Text("loose")),
            ),
            rows,
        )
    }

    @Test
    fun a_field_opens_by_its_link_only() {
        // A source that is plain text has no link.
        assertEquals(
            listOf(DetailsRow("Source", RowValue.Text("Scanned artwork"))),
            fieldRows(listOf(field("source", null, DetailsValue.Text("Scanned artwork")))),
        )
        // One with its scheme left off opens with https://, as the core gives it.
        assertEquals(
            listOf(DetailsRow("Source", RowValue.Url("example.org/a", "https://example.org/a"))),
            fieldRows(listOf(field("source", null, DetailsValue.Text("example.org/a"), "https://example.org/a"))),
        )
        // A web address with no link is only shown.
        assertEquals(
            listOf(DetailsRow("Home", RowValue.Text("ftp://example.org"))),
            fieldRows(listOf(field("home", "Home", DetailsValue.Url("ftp://example.org")))),
        )
    }

    @Test
    fun fields_with_no_value_leave_out_the_section() {
        assertTrue(sections(details(fields = listOf(field("artist", null, null)))).none { it is DetailsSection.Fields })
    }

    private fun fileRows(d: Details) = (sections(d).last() as DetailsSection.File).rows

    @Test
    fun the_file_section_has_kind_and_type_and_size_with_dimensions() {
        assertEquals(
            listOf(
                DetailsRow("Kind", RowValue.Text("Image, PNG")),
                DetailsRow("Size", RowValue.Text("2480 × 3508, 2.4 MB")),
            ),
            fileRows(details()),
        )
    }

    @Test
    fun a_file_without_dimensions_or_a_type_shows_what_it_has() {
        assertEquals(
            listOf(DetailsRow("Kind", RowValue.Text("File")), DetailsRow("Size", RowValue.Text("2.4 MB"))),
            fileRows(details(files = files(ItemKind.OTHER, null, null, null))),
        )
    }

    @Test
    fun a_video_or_a_sound_has_a_length_and_a_picture_does_not() {
        val video = fileRows(details(files = files(ItemKind.VIDEO, "MP4", duration = 65_000uL)))
        assertEquals(DetailsRow("Length", RowValue.Text("1:05")), video[2])
        val sound = fileRows(details(files = files(ItemKind.AUDIO, "MP3", null, null, duration = 3_723_000uL)))
        assertEquals(DetailsRow("Length", RowValue.Text("1:02:03")), sound.last())
        assertEquals(2, fileRows(details(files = files(duration = 5000uL))).size)
        // A length the item does not have is left out.
        assertEquals(2, fileRows(details(files = files(ItemKind.VIDEO, "MP4", duration = null))).size)
    }

    @Test
    fun pages_versions_and_attachments_are_counted_only_when_there_is_more_than_one() {
        assertEquals(
            listOf("Kind", "Size", "Pages", "Versions", "Attachments"),
            fileRows(details(files = files(pages = 3u, versions = 5u, attachments = 2u))).map { it.name },
        )
        assertEquals(
            DetailsRow("Pages", RowValue.Text("3")),
            fileRows(details(files = files(pages = 3u))).last(),
        )
        assertEquals(2, fileRows(details(files = files(pages = 1u, versions = 1u, attachments = 1u))).size)
    }

    @Test
    fun an_original_is_a_row_after_size_and_length_with_its_type_and_size() {
        val original = DetailsOriginal("JPEG XL", 3_100_000uL)
        val rows = fileRows(details(files = files(ItemKind.VIDEO, "WebM", duration = 65_000uL, pages = 2u, original = original)))
        assertEquals(listOf("Kind", "Size", "Length", "Original", "Pages"), rows.map { it.name })
        assertEquals(RowValue.Text("JPEG XL, 3.1 MB"), rows[3].value)
    }

    @Test
    fun an_original_of_a_type_with_no_name_is_its_size_alone() {
        val rows = fileRows(details(files = files(original = DetailsOriginal(null, 3_100_000uL))))
        assertEquals(DetailsRow("Original", RowValue.Text("3.1 MB")), rows.last())
    }

    @Test
    fun a_length_is_minutes_and_seconds_with_hours_when_there_are_some() {
        assertEquals("0:00", lengthText(0))
        assertEquals("0:09", lengthText(9_999))
        assertEquals("10:00", lengthText(600_000))
        assertEquals("1:00:00", lengthText(3_600_000))
    }

    @Test
    fun the_details_are_a_pane_from_840_dp_wide_and_the_sheet_has_a_half_way_stop_from_480_dp_high() {
        assertFalse(detailsAsPane(839f))
        assertTrue(detailsAsPane(840f))
        assertFalse(sheetHasHalf(479f))
        assertTrue(sheetHasHalf(480f))
    }

    // --- The state of the section: on numbers, so on virtual time ---

    private fun viewer(details: Details? = null, status: ViewerStatus = ViewerStatus.Ready) =
        ViewerState(0uL, 1uL, 0uL, 0uL, false, false, null, status, details)

    @Test
    fun the_details_are_shown_once_read() {
        val d = details()
        assertEquals(DetailsState.Shown(d), detailsState(viewer(d), startedMs = 0, nowMs = 5_000))
    }

    @Test
    fun the_ring_stands_in_only_after_more_than_a_second() {
        assertEquals(DetailsState.Waiting(false), detailsState(viewer(), 100, 100))
        assertEquals(DetailsState.Waiting(false), detailsState(viewer(), 100, 1_100))
        assertEquals(DetailsState.Waiting(true), detailsState(viewer(), 100, 1_101))
        assertEquals(DetailsState.Waiting(false), detailsState(viewer(status = ViewerStatus.Loading), 0, 10))
    }

    @Test
    fun a_failed_read_says_so_with_try_again_when_it_can_be_retried() {
        val retry = viewer(status = ViewerStatus.Failed(GridFailure.NoAnswer, true))
        assertEquals(DetailsState.Failed(true), detailsState(retry, 0, 10))
        val final = viewer(status = ViewerStatus.Failed(GridFailure.NotAllowed, false))
        assertEquals(DetailsState.Failed(false), detailsState(final, 0, 10))
        assertEquals(DetailsState.Failed(false), detailsState(viewer(status = ViewerStatus.Gone), 0, 10))
        assertEquals(DetailsState.Failed(false), detailsState(viewer(status = ViewerStatus.Trashed), 0, 10))
    }

    @Test
    fun what_was_read_stays_shown_when_the_item_then_fails() {
        val d = details()
        assertEquals(
            DetailsState.Shown(d),
            detailsState(viewer(d, ViewerStatus.Failed(GridFailure.NoAnswer, true)), 0, 9_000),
        )
    }

    @Test
    fun a_sheet_resized_keeps_its_stop_and_half_way_becomes_full_where_there_is_no_half() {
        assertEquals(SheetStop.Half, stopAfterResize(SheetStop.Half, hasHalf = true))
        assertEquals(SheetStop.Full, stopAfterResize(SheetStop.Half, hasHalf = false))
        assertEquals(SheetStop.Full, stopAfterResize(SheetStop.Full, hasHalf = true))
        assertEquals(SheetStop.Full, stopAfterResize(SheetStop.Full, hasHalf = false))
        for (hasHalf in listOf(true, false)) assertEquals(SheetStop.Closed, stopAfterResize(SheetStop.Closed, hasHalf))
    }

    @Test
    fun a_sheet_starts_closed_unless_the_details_are_open_and_then_half_way_when_it_can_be() {
        assertEquals(SheetStop.Closed, initialStop(open = false, hasHalf = true))
        assertEquals(SheetStop.Closed, initialStop(open = false, hasHalf = false))
        assertEquals(SheetStop.Half, initialStop(open = true, hasHalf = true))
        assertEquals(SheetStop.Full, initialStop(open = true, hasHalf = false))
    }

    @Test
    fun the_second_before_the_ring_starts_afresh_with_each_read() {
        val start = ReadStart()
        assertEquals(100L, start.of("a" to 0, 100))
        assertEquals(100L, start.of("a" to 0, 5_000))
        // Try again is a new read: its second begins now, and the ring is not shown at once.
        val retried = start.of("a" to 1, 6_000)
        assertEquals(6_000L, retried)
        assertEquals(DetailsState.Waiting(false), detailsState(viewer(), retried, 6_100))
        assertEquals(DetailsState.Waiting(true), detailsState(viewer(), retried, 7_001))
        // Another item begins its own.
        assertEquals(8_000L, start.of("b" to 0, 8_000))
    }
}
