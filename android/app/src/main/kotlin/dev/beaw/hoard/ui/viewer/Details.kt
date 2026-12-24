// What the details show, built from the core's `Details`, with no Android types so host tests
// run it (docs/design/android-screens.md, "Details").
package dev.beaw.hoard.ui.viewer

import dev.beaw.hoard.core.Details
import dev.beaw.hoard.core.DetailsValue
import dev.beaw.hoard.core.ItemKind
import dev.beaw.hoard.core.PathStep
import dev.beaw.hoard.core.ViewerState
import dev.beaw.hoard.core.ViewerStatus

/** The window width from which the details are a pane at the end rather than a sheet, in dp. */
const val DETAILS_PANE_FROM_DP = 840f

/** The pane's width, in dp. */
const val DETAILS_PANE_DP = 360f

/** The sheet's widest, in dp. */
const val DETAILS_SHEET_MAX_DP = 640f

/** A window lower than this has no half-way stop for the sheet, in dp. */
const val DETAILS_HALF_FROM_DP = 480f

/** Whether a window [widthDp] wide shows the details as a pane. */
fun detailsAsPane(widthDp: Float): Boolean = widthDp >= DETAILS_PANE_FROM_DP

/** Whether the sheet has a half-way stop in a window [heightDp] high. */
fun sheetHasHalf(heightDp: Float): Boolean = heightDp >= DETAILS_HALF_FROM_DP

/** The words the rows are named and written in: the catalog and the locale, behind one seam. */
interface DetailsFormat {
    fun label(label: DetailsLabel): String

    /** A date in the locale's medium form, such as "2 Dec 2026". */
    fun date(ms: Long): String

    /** "{date}, {name}". */
    fun moment(date: String, by: String): String

    /** "{kind}, {type}". */
    fun kindAndType(kind: String, type: String): String

    /** The name of a kind of item: "Image", "Video", "Sound". */
    fun kindName(kind: ItemKind): String

    /** "2480 × 3508". */
    fun dimensions(width: Long, height: Long): String

    /** A size in the locale's units: "2.4 MB". */
    fun size(bytes: Long): String

    /** An original's "{type}, {size}". */
    fun typeAndSize(type: String, size: String): String

    /** "{dimensions}, {size}". */
    fun dimensionsAndSize(dimensions: String, size: String): String

    /** A number in the locale. */
    fun number(value: Double): String

    fun yes(): String

    fun no(): String
}

/** The row names the details use. */
enum class DetailsLabel { Rating, Source, Artist, Album, Created, Added, Changed, Kind, Size, Length, Original, Pages, Versions, Attachments }

/** What a chip stands for, which says its icon. */
enum class ChipKind { Tag, Collection }

/** A tag's or collection's chip: [name] on it, [path] ("Reference › Anatomy") in its tooltip, [id] for the place it opens. */
data class DetailsChip(val id: Long, val name: String, val kind: ChipKind, val path: String)

/** What a field's value is drawn as. */
sealed interface RowValue {
    /** A rating: five stars, filled up to [filled]. */
    data class Stars(val filled: Int) : RowValue

    data class Text(val text: String) : RowValue

    /** A value shown as [text] that opens [address], the link the core gives it, in the browser. */
    data class Url(val text: String, val address: String) : RowValue
}

/** A row of the Fields or the File section: the name at the start, the value at the end. */
data class DetailsRow(val name: String, val value: RowValue)

/** What the details scroll through, each section left out when it has nothing, but the file's. */
sealed interface DetailsSection {
    /** The title and the description, with no heading; a part the item lacks is null. */
    data class Heading(val title: String?, val description: String?) : DetailsSection

    data class Tags(val chips: List<DetailsChip>) : DetailsSection

    data class Collections(val chips: List<DetailsChip>) : DetailsSection

    data class Fields(val rows: List<DetailsRow>) : DetailsSection

    data class File(val rows: List<DetailsRow>) : DetailsSection
}

/** A path as one line: the ancestors, then the place, joined by " › ". */
fun pathText(path: List<PathStep>, name: String): String = (path.map { it.name } + name).joinToString(" › ")

/** A length in milliseconds as "1:05" or "1:02:03". */
fun lengthText(ms: Long): String {
    val seconds = ms.coerceAtLeast(0) / 1000
    val h = seconds / 3600
    val m = seconds % 3600 / 60
    val s = seconds % 60
    return if (h > 0) "%d:%02d:%02d".format(h, m, s) else "%d:%02d".format(m, s)
}

private fun labelOfKey(key: String): DetailsLabel? = when (key.lowercase()) {
    "rating" -> DetailsLabel.Rating
    "source" -> DetailsLabel.Source
    "artist" -> DetailsLabel.Artist
    "album" -> DetailsLabel.Album
    "date" -> DetailsLabel.Created
    "added" -> DetailsLabel.Added
    "changed" -> DetailsLabel.Changed
    else -> null
}

/** A field's row value: one with a link opens it, and nothing else opens. */
private fun valueOf(value: DetailsValue, link: String?, format: DetailsFormat): RowValue =
    when (val shown = valueOf(value, format)) {
        is RowValue.Text -> if (link != null) RowValue.Url(shown.text, link) else shown
        else -> shown
    }

private fun valueOf(value: DetailsValue, format: DetailsFormat): RowValue = when (value) {
    is DetailsValue.Text -> RowValue.Text(value.value)
    is DetailsValue.Url -> RowValue.Text(value.value)
    is DetailsValue.Number -> RowValue.Text(format.number(value.value))
    is DetailsValue.Rating -> RowValue.Stars(value.value.toInt().coerceIn(0, 5))
    is DetailsValue.Date -> RowValue.Text(format.date(value.ms))
    is DetailsValue.YesNo -> RowValue.Text(if (value.value) format.yes() else format.no())
    is DetailsValue.Choice -> RowValue.Text(value.name)
    is DetailsValue.Moment -> {
        val date = format.date(value.ms)
        RowValue.Text(value.by?.let { format.moment(date, it) } ?: date)
    }
}

private fun nonBlank(text: String?): String? = text?.takeIf { it.isNotBlank() }

/**
 * The sections for [details]: the heading, Tags, Collections, Fields and File, each but the
 * last left out when it has nothing to show.
 */
fun detailsSections(details: Details, format: DetailsFormat): List<DetailsSection> = buildList {
    val title = nonBlank(details.title)
    val description = nonBlank(details.description)
    if (title != null || description != null) add(DetailsSection.Heading(title, description))
    if (details.tags.isNotEmpty()) {
        add(DetailsSection.Tags(details.tags.map { DetailsChip(it.id, it.name, ChipKind.Tag, pathText(it.path, it.name)) }))
    }
    if (details.collections.isNotEmpty()) {
        add(
            DetailsSection.Collections(
                details.collections.map { DetailsChip(it.id, it.name, ChipKind.Collection, pathText(it.path, it.name)) },
            ),
        )
    }
    // A field shows only when the item has a value for it.
    val fields = details.fields.mapNotNull { field ->
        val value = field.value ?: return@mapNotNull null
        val name = field.name ?: labelOfKey(field.key)?.let(format::label) ?: field.key
        DetailsRow(name, valueOf(value, field.link, format))
    }
    if (fields.isNotEmpty()) add(DetailsSection.Fields(fields))
    add(DetailsSection.File(fileRows(details, format)))
}

private fun fileRows(details: Details, format: DetailsFormat): List<DetailsRow> {
    val files = details.files
    val kind = format.kindName(files.kind)
    val rows = mutableListOf<DetailsRow>()
    fun row(label: DetailsLabel, text: String) = rows.add(DetailsRow(format.label(label), RowValue.Text(text)))
    row(DetailsLabel.Kind, nonBlank(files.typeName)?.let { format.kindAndType(kind, it) } ?: kind)
    val size = format.size(files.size.toLong())
    val width = files.width
    val height = files.height
    row(
        DetailsLabel.Size,
        if (width != null && height != null) {
            format.dimensionsAndSize(format.dimensions(width.toLong(), height.toLong()), size)
        } else {
            size
        },
    )
    val length = files.durationMs
    if ((files.kind == ItemKind.VIDEO || files.kind == ItemKind.AUDIO) && length != null) {
        row(DetailsLabel.Length, lengthText(length.toLong()))
    }
    files.original?.let { original ->
        val originalSize = format.size(original.size.toLong())
        row(DetailsLabel.Original, nonBlank(original.typeName)?.let { format.typeAndSize(it, originalSize) } ?: originalSize)
    }
    if (files.pages > 1u) row(DetailsLabel.Pages, format.number(files.pages.toDouble()))
    if (files.versions > 1u) row(DetailsLabel.Versions, format.number(files.versions.toDouble()))
    if (files.attachments > 1u) row(DetailsLabel.Attachments, format.number(files.attachments.toDouble()))
    return rows
}

/** What the details draw below the title, by what the viewer has read. */
sealed interface DetailsState {
    data class Shown(val details: Details) : DetailsState

    /** The read is under way; [ring] once it has lasted more than a second ([ringShown]). */
    data class Waiting(val ring: Boolean) : DetailsState

    /** "Couldn’t load the details", with Try again when [canRetry]. */
    data class Failed(val canRetry: Boolean) : DetailsState
}

/**
 * The details' state for [state], whose read began at [startedMs] when it is [nowMs] (both in
 * the same clock, so a test needs none).
 */
fun detailsState(state: ViewerState, startedMs: Long, nowMs: Long): DetailsState {
    state.details?.let { return DetailsState.Shown(it) }
    return when (val status = state.status) {
        is ViewerStatus.Failed -> DetailsState.Failed(status.canRetry)
        is ViewerStatus.Gone, is ViewerStatus.Trashed -> DetailsState.Failed(false)
        else -> DetailsState.Waiting(ringShown(nowMs - startedMs))
    }
}

/** Where the sheet stops. */
enum class SheetStop { Closed, Half, Full }

/** The stop a sheet starts at: closed when the details are not open, else half way when the window has that stop, else full. */
fun initialStop(open: Boolean, hasHalf: Boolean): SheetStop = when {
    !open -> SheetStop.Closed
    hasHalf -> SheetStop.Half
    else -> SheetStop.Full
}

/** The stop a sheet at [stop] takes once the window is resized: half way becomes full where there is no half-way stop, and no stop becomes closed. */
fun stopAfterResize(stop: SheetStop, hasHalf: Boolean): SheetStop =
    if (stop == SheetStop.Half && !hasHalf) SheetStop.Full else stop

/**
 * When the read of the details began, kept per [key] (the item and its attempt): the second
 * before the ring starts afresh with each read, not once for the item.
 */
class ReadStart {
    private var key: Any? = null
    private var at = 0L

    /** The time the read for [key] began: [nowMs] the first time asked, and the same after. */
    fun of(key: Any?, nowMs: Long): Long {
        if (key != this.key || this.key == null) {
            this.key = key
            at = nowMs
        }
        return at
    }
}
