// What the details draw: their contents, the pane at the end and the sheet that is not modal
// (docs/design/android-screens.md, "Details").
package dev.beaw.hoard.ui.viewer

import android.content.ClipData
import android.content.Context
import android.os.Build
import android.os.SystemClock
import android.text.format.Formatter
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.gestures.Orientation
import androidx.compose.foundation.gestures.anchoredDraggable
import androidx.compose.foundation.gestures.animateTo
import androidx.compose.foundation.gestures.AnchoredDraggableDefaults
import androidx.compose.foundation.gestures.AnchoredDraggableState
import androidx.compose.foundation.gestures.FlingBehavior
import androidx.compose.foundation.gestures.ScrollScope
import androidx.compose.foundation.gestures.DraggableAnchors
import androidx.compose.foundation.interaction.DragInteraction
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.safeContent
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBars
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AssistChip
import androidx.compose.material3.BottomSheetDefaults
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.ListItem
import androidx.compose.material3.ListItemDefaults
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.PlainTooltip
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TooltipAnchorPosition
import androidx.compose.material3.TooltipDefaults
import androidx.compose.material3.TooltipBox
import androidx.compose.material3.rememberTooltipState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.input.nestedscroll.NestedScrollConnection
import androidx.compose.ui.input.nestedscroll.NestedScrollSource
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.platform.ClipEntry
import androidx.compose.ui.platform.LocalClipboard
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Velocity
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import dev.beaw.hoard.R
import dev.beaw.hoard.core.ItemKind
import dev.beaw.hoard.core.ViewerState
import java.text.DateFormat
import java.text.NumberFormat
import java.util.Locale
import androidx.compose.runtime.mutableStateOf
import kotlin.math.abs
import kotlin.math.roundToInt
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/** [DetailsFormat] in the catalog's words and the [locale]'s numbers, dates and units. */
private class AndroidDetailsFormat(private val context: Context, private val locale: Locale) : DetailsFormat {
    private val numbers = NumberFormat.getInstance(locale)
    private val dates = DateFormat.getDateInstance(DateFormat.MEDIUM, locale)

    override fun label(label: DetailsLabel): String = context.getString(
        when (label) {
            DetailsLabel.Rating -> R.string.details_rating
            DetailsLabel.Source -> R.string.details_source
            DetailsLabel.Artist -> R.string.details_artist
            DetailsLabel.Album -> R.string.details_album
            DetailsLabel.Created -> R.string.details_created
            DetailsLabel.Added -> R.string.details_added
            DetailsLabel.Changed -> R.string.details_changed
            DetailsLabel.Kind -> R.string.details_kind
            DetailsLabel.Size -> R.string.details_size
            DetailsLabel.Length -> R.string.details_length
            DetailsLabel.Original -> R.string.details_original
            DetailsLabel.Pages -> R.string.details_pages
            DetailsLabel.Versions -> R.string.details_versions
            DetailsLabel.Attachments -> R.string.details_attachments
        },
    )

    override fun date(ms: Long): String = dates.format(java.util.Date(ms))
    override fun moment(date: String, by: String): String = context.getString(R.string.details_moment, date, by)
    override fun kindAndType(kind: String, type: String): String = context.getString(R.string.details_kind_and_type, kind, type)

    override fun kindName(kind: ItemKind): String = context.getString(
        when (kind) {
            ItemKind.IMAGE -> R.string.details_kind_image
            ItemKind.ANIMATION -> R.string.details_kind_animation
            ItemKind.VIDEO -> R.string.details_kind_video
            ItemKind.AUDIO -> R.string.details_kind_sound
            ItemKind.OTHER -> R.string.details_kind_other
        },
    )

    override fun dimensions(width: Long, height: Long): String =
        context.getString(R.string.details_dimensions, width.toString(), height.toString())

    override fun size(bytes: Long): String = Formatter.formatShortFileSize(context, bytes)
    override fun typeAndSize(type: String, size: String): String = context.getString(R.string.details_type_and_size, type, size)
    override fun dimensionsAndSize(dimensions: String, size: String): String =
        context.getString(R.string.details_dimensions_and_size, dimensions, size)

    override fun number(value: Double): String = numbers.format(value)
    override fun yes(): String = context.getString(R.string.details_yes)
    override fun no(): String = context.getString(R.string.details_no)
}

@Composable
private fun rememberDetailsFormat(): DetailsFormat {
    val context = LocalContext.current
    val locale = LocalConfiguration.current.locales[0]
    return remember(context, locale) { AndroidDetailsFormat(context, locale) }
}

/**
 * The details' contents, scrolling as one: what was read for [viewer] (its [attempt]th read), a ring in its place after a second, or "Couldn’t load the details" with Try again.
 * A chip opens its place through [onChip]; a long press on a field's value copies it, and
 * [onCopied] is told so it can say so where Android does not.
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun DetailsContent(
    viewer: ViewerState?,
    attempt: Int,
    onChip: (DetailsChip) -> Unit,
    onRetry: () -> Unit,
    onCopied: () -> Unit,
    modifier: Modifier = Modifier,
    scroll: Boolean = true,
) {
    val format = rememberDetailsFormat()
    val itemId = viewer?.item?.id
    // The read began when the item was shown: after a second a ring stands in its place.
    val clock = remember { ReadStart() }
    val started = clock.of(itemId to attempt, SystemClock.elapsedRealtime())
    var now by remember(itemId, attempt) { mutableLongStateOf(started) }
    val shown = viewer?.let { detailsState(it, started, now) }
    val waiting = shown as? DetailsState.Waiting
    LaunchedEffect(itemId, attempt, waiting != null && !waiting.ring) {
        if (waiting != null && !waiting.ring) {
            delay(RING_AFTER_MS + 1)
            now = SystemClock.elapsedRealtime()
        }
    }
    Column(
        modifier
            .fillMaxWidth()
            .then(if (scroll) Modifier.verticalScroll(rememberScrollState()) else Modifier)
            .padding(horizontal = 16.dp, vertical = 8.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        when (shown) {
            is DetailsState.Shown -> detailsSections(shown.details, format).forEach { section ->
                when (section) {
                    is DetailsSection.Heading -> Heading(section.title, section.description)
                    is DetailsSection.Tags -> Chips(R.string.details_tags, section.chips, onChip)
                    is DetailsSection.Collections -> Chips(R.string.details_collections, section.chips, onChip)
                    is DetailsSection.Fields -> Rows(R.string.details_fields, section.rows, onCopied)
                    is DetailsSection.File -> Rows(R.string.details_file, section.rows, onCopied)
                }
            }
            else -> {
                if (waiting?.ring == true) {
                    Box(Modifier.fillMaxWidth().padding(vertical = 24.dp), contentAlignment = Alignment.Center) {
                        CircularProgressIndicator()
                    }
                }
                if (shown is DetailsState.Failed) {
                    Column(Modifier.fillMaxWidth().padding(vertical = 16.dp), horizontalAlignment = Alignment.CenterHorizontally) {
                        Text(stringResource(R.string.details_could_not_load), color = MaterialTheme.colorScheme.onSurfaceVariant)
                        if (shown.canRetry) TextButton(onRetry) { Text(stringResource(R.string.try_again)) }
                    }
                }
            }
        }
    }
}

@Composable
private fun Heading(title: String?, description: String?) {
    Column(Modifier.padding(vertical = 8.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
        if (title != null) Text(title, style = MaterialTheme.typography.titleLarge)
        if (description != null) Text(description, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
    }
}

@Composable
private fun SectionTitle(heading: Int) {
    Text(
        stringResource(heading),
        Modifier.padding(top = 8.dp),
        style = MaterialTheme.typography.titleSmall,
        color = MaterialTheme.colorScheme.primary,
    )
}

@OptIn(ExperimentalLayoutApi::class, ExperimentalMaterial3Api::class)
@Composable
private fun Chips(heading: Int, chips: List<DetailsChip>, onChip: (DetailsChip) -> Unit) {
    SectionTitle(heading)
    FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        for (chip in chips) {
            // The whole path on a long press, or a pointer resting on it.
            TooltipBox(
                TooltipDefaults.rememberTooltipPositionProvider(TooltipAnchorPosition.Above),
                tooltip = { PlainTooltip { Text(chip.path) } },
                state = rememberTooltipState(),
            ) {
                AssistChip(
                    onClick = { onChip(chip) },
                    label = { Text(chip.name, maxLines = 1, overflow = TextOverflow.Ellipsis) },
                    leadingIcon = {
                        val icon = if (chip.kind == ChipKind.Tag) R.drawable.sell else R.drawable.folder
                        Icon(painterResource(icon), null, Modifier.size(18.dp))
                    },
                )
            }
        }
    }
}

@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun Rows(heading: Int, rows: List<DetailsRow>, onCopied: () -> Unit) {
    SectionTitle(heading)
    val clipboard = LocalClipboard.current
    val uris = LocalUriHandler.current
    val scope = rememberCoroutineScope()
    for (row in rows) {
        val text = when (val value = row.value) {
            is RowValue.Text -> value.text
            is RowValue.Url -> value.text
            is RowValue.Stars -> null
        }
        // A long press copies the value; a value with a link opens it in the browser.
        val click = if (text == null) {
            Modifier
        } else {
            Modifier.combinedClickable(
                onClick = { (row.value as? RowValue.Url)?.let { runCatching { uris.openUri(it.address) } } },
                onLongClick = {
                    scope.launch {
                        clipboard.setClipEntry(ClipEntry(ClipData.newPlainText(row.name, text)))
                        // Android 13 and later say so themselves.
                        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU) onCopied()
                    }
                },
            )
        }
        ListItem(
            modifier = click,
            trailingContent = {
                when (val value = row.value) {
                    is RowValue.Stars -> Row {
                        for (i in 1..5) {
                            Icon(
                                painterResource(if (i <= value.filled) R.drawable.star_fill else R.drawable.star),
                                null,
                                Modifier.size(20.dp),
                                tint = MaterialTheme.colorScheme.primary,
                            )
                        }
                    }
                    is RowValue.Text -> RowText(value.text, MaterialTheme.colorScheme.onSurfaceVariant)
                    is RowValue.Url -> RowText(value.text, MaterialTheme.colorScheme.primary)
                }
            },
            colors = ListItemDefaults.colors(containerColor = androidx.compose.ui.graphics.Color.Transparent),
        ) { Text(row.name) }
    }
}

@Composable
private fun RowText(text: String, color: androidx.compose.ui.graphics.Color) {
    Text(
        text,
        Modifier.widthIn(max = 200.dp),
        color = color,
        textAlign = TextAlign.End,
        maxLines = 3,
        overflow = TextOverflow.Ellipsis,
        style = MaterialTheme.typography.bodyMedium,
    )
}

/** The pane at the end from 840 dp: 360 dp wide, rounded at its start, under the system bars' insets, with no bar of its own. */
@Composable
fun DetailsPane(modifier: Modifier = Modifier, content: @Composable () -> Unit) {
    Surface(
        modifier
            .widthIn(min = DETAILS_PANE_DP.dp, max = DETAILS_PANE_DP.dp),
        shape = RoundedCornerShape(topStart = 28.dp, bottomStart = 28.dp),
        color = MaterialTheme.colorScheme.surfaceContainer,
    ) {
        Box(
            Modifier.windowInsetsPadding(
                WindowInsets.safeContent.only(WindowInsetsSides.Top + WindowInsetsSides.Bottom + WindowInsetsSides.End),
            ),
        ) { content() }
    }
}

/**
 * The sheet that is not modal: its place, which the media above it is fitted by. Closed, half
 * way up the window (when the window is high enough, [sheetHasHalf]) or full, under the status bar.
 */
@Stable
class DetailsSheetState(initial: SheetStop) {
    val drag = AnchoredDraggableState(initial)

    private var insetPx by mutableFloatStateOf(0f)

    fun measured(topInset: Float) {
        insetPx = topInset
    }

    /**
     * How much of the bottom of a window [windowPx] high the media is kept out of: the sheet's
     * height, up to half the window; none when there is no half-way stop ([hasHalf]). Before the
     * sheet is laid out it is what its stop will make of it, so the first frame has the media's
     * place the viewer grows into.
     */
    fun mediaBottom(windowPx: Float, hasHalf: Boolean): Float {
        if (!hasHalf || shut) return 0f
        val offset = drag.offset
        if (offset.isNaN()) return windowPx / 2f
        return (windowPx - (insetPx + offset)).coerceIn(0f, windowPx / 2f)
    }

    /**
     * Brings the sheet to where [open] says: closed, or the stop it is open at, else the one it
     * opens at. An animation cut short leaves the sheet between two stops with the nearer as its
     * target, so it is at rest only where its place is that stop's too.
     */
    suspend fun follow(open: Boolean, hasHalf: Boolean) {
        val target = drag.targetValue
        val to = if (open && target != SheetStop.Closed) target else initialStop(open, hasHalf)
        if (target != to || !restsAt(to)) drag.animateTo(to)
    }

    /** Whether the sheet lies at [stop], or will once it is laid out; within the half pixel a fling may stop short. */
    private fun restsAt(stop: SheetStop): Boolean =
        drag.offset.isNaN() || abs(drag.offset - drag.anchors.positionOf(stop)) <= 0.5f

    /** Whether a finger has the sheet by its handle now. */
    private var held by mutableStateOf(false)

    /** Whether a finger moved the sheet since it last came to rest. */
    private var byHand = false

    /** The stop the sheet lies at with nothing moving it, or null. */
    val rest: SheetStop?
        get() = drag.settledValue.takeIf { !held && it == drag.targetValue && restsAt(it) }

    /** Whether the sheet lies shut. */
    val shut: Boolean get() = rest == SheetStop.Closed

    /** A finger takes the sheet by its handle, or lets go of it. */
    fun hold(taken: Boolean) {
        held = taken
        if (taken) byHand = true
    }

    /** Moves the sheet by [delta] pixels with a finger on its contents; how much of it was used. */
    fun pull(delta: Float): Float = drag.dispatchRawDelta(delta).also { if (it != 0f) byHand = true }

    /**
     * Lets the sheet go at [velocity], to the stop [fling] takes it to; how much of it was not
     * used. A sheet the viewer is moving is left to it: a scroll of the contents that ends
     * meanwhile does not undo a close.
     */
    suspend fun letGo(velocity: Float, fling: FlingBehavior): Float {
        if (drag.isAnimationRunning) return velocity
        var left = velocity
        // Within the state's own drag, which is what makes the stop it ends at the settled one.
        drag.anchoredDrag { anchors ->
            val scope = object : ScrollScope {
                override fun scrollBy(pixels: Float): Float {
                    val from = drag.offset
                    val to = (from + pixels).coerceIn(anchors.minPosition(), anchors.maxPosition())
                    dragTo(to)
                    if (to != from) byHand = true
                    return to - from
                }
            }
            left = with(fling) { with(scope) { performFling(velocity) } }
        }
        return left
    }

    /**
     * What the details' state must become now the sheet lies at [stop]: open or closed when a
     * finger, and not the viewer, brought it to the other of what [open] says; else null.
     */
    fun moved(stop: SheetStop, open: Boolean): Boolean? {
        if (!byHand) return null
        byHand = false
        return (stop != SheetStop.Closed).takeIf { it != open }
    }

    /**
     * Whether any of the sheet is shown or on its way: until it lies shut, since taking it away
     * ends what moves it, and leaves it and the media above it where they were.
     */
    val showing: Boolean get() = !shut
}

/**
 * Drags the sheet with the contents' scroll: up first moves the sheet to its top, and a pull
 * down from the contents' top moves it down, as Material's does.
 */
private class SheetScroll(
    private val state: DetailsSheetState,
    private val fling: FlingBehavior,
) : NestedScrollConnection {
    override fun onPreScroll(available: Offset, source: NestedScrollSource): Offset =
        if (available.y < 0f && source == NestedScrollSource.UserInput) Offset(0f, state.pull(available.y)) else Offset.Zero

    override fun onPostScroll(consumed: Offset, available: Offset, source: NestedScrollSource): Offset =
        if (source == NestedScrollSource.UserInput) Offset(0f, state.pull(available.y)) else Offset.Zero

    override suspend fun onPreFling(available: Velocity): Velocity {
        val toFling = available.y
        return if (toFling < 0f && state.drag.offset > state.drag.anchors.minPosition()) {
            Velocity(0f, toFling - state.letGo(toFling, fling))
        } else {
            Velocity.Zero
        }
    }

    override suspend fun onPostFling(consumed: Velocity, available: Velocity): Velocity {
        state.letGo(available.y, fling)
        return available
    }
}

/**
 * The details as a bottom sheet that is not modal (under 840 dp wide): nothing is dimmed and
 * what is behind it stays usable. It is 640 dp wide at most, centred. [open] is the viewer's;
 * [onMoved] says a finger brought the sheet shut, or open again as it closed.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun DetailsSheet(
    state: DetailsSheetState,
    open: Boolean,
    hasHalf: Boolean,
    onMoved: (open: Boolean) -> Unit,
    modifier: Modifier = Modifier,
    content: @Composable () -> Unit,
) {
    val windowPx = LocalWindowInfo.current.containerSize.height.toFloat()
    val topInset = WindowInsets.statusBars.asPaddingValues().calculateTopPadding()
    val insetPx = with(androidx.compose.ui.platform.LocalDensity.current) { topInset.toPx() }
    SideEffect { state.measured(insetPx) }
    val drag = state.drag
    val openNow by rememberUpdatedState(open)
    val moved by rememberUpdatedState(onMoved)
    // Opened or closed by the viewer; dragged shut or open by the person.
    LaunchedEffect(open, hasHalf) { state.follow(open, hasHalf) }
    val hand = remember { MutableInteractionSource() }
    LaunchedEffect(state) {
        hand.interactions.collect {
            when (it) {
                is DragInteraction.Start -> state.hold(true)
                is DragInteraction.Stop, is DragInteraction.Cancel -> state.hold(false)
            }
        }
    }
    LaunchedEffect(state) {
        snapshotFlow { state.rest }.collect { stop -> stop?.let { state.moved(it, openNow) }?.let(moved) }
    }
    BoxWithConstraints(modifier.fillMaxSize().windowInsetsPadding(WindowInsets.statusBars.only(WindowInsetsSides.Top))) {
        val height = constraints.maxHeight.toFloat()
        val halfAt = (height - windowPx / 2f).coerceAtLeast(0f)
        val anchors = remember(height, hasHalf, halfAt) {
            DraggableAnchors {
                SheetStop.Closed at height
                if (hasHalf) SheetStop.Half at halfAt
                SheetStop.Full at 0f
            }
        }
        // A resize keeps the stop the sheet is at, and never closes it.
        SideEffect { if (height > 0f) drag.updateAnchors(anchors, stopAfterResize(drag.targetValue, hasHalf)) }
        val fling = AnchoredDraggableDefaults.flingBehavior(drag, positionalThreshold = { distance -> distance * 0.5f })
        val connection = remember(drag, fling) { SheetScroll(state, fling) }
        Surface(
            Modifier
                .align(Alignment.TopCenter)
                .widthIn(max = DETAILS_SHEET_MAX_DP.dp)
                .fillMaxSize()
                .offset { IntOffset(0, (if (drag.offset.isNaN()) height else drag.offset).roundToInt()) }
                .nestedScroll(connection)
                .anchoredDraggable(drag, Orientation.Vertical, interactionSource = hand, flingBehavior = fling),
            shape = RoundedCornerShape(topStart = 28.dp, topEnd = 28.dp),
            color = MaterialTheme.colorScheme.surfaceContainerLow,
            tonalElevation = 1.dp,
            shadowElevation = 3.dp,
        ) {
            Column(Modifier.fillMaxSize()) {
                Box(Modifier.fillMaxWidth(), contentAlignment = Alignment.Center) { BottomSheetDefaults.DragHandle() }
                Box(
                    Modifier
                        .weight(1f)
                        .windowInsetsPadding(WindowInsets.navigationBars.only(WindowInsetsSides.Bottom)),
                ) { content() }
            }
        }
    }
}
