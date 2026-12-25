package dev.beaw.hoard.ui.grid

import androidx.annotation.DrawableRes
import androidx.annotation.StringRes
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.statusBars
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.clickable
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.pulltorefresh.PullToRefreshBox
import androidx.compose.material3.pulltorefresh.PullToRefreshDefaults
import androidx.compose.material3.pulltorefresh.rememberPullToRefreshState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.layout.positionInWindow
import androidx.compose.ui.unit.toSize
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import coil3.compose.AsyncImage
import coil3.network.HttpException
import coil3.request.ImageRequest
import dev.beaw.hoard.ui.Ask
import dev.beaw.hoard.ui.HeldPicture
import dev.beaw.hoard.ui.asked
import dev.beaw.hoard.ui.pictureKey
import dev.beaw.hoard.ui.pictureRequest
import dev.beaw.hoard.ui.sent
import dev.beaw.hoard.R
import dev.beaw.hoard.core.GridChild
import dev.beaw.hoard.core.GridItem
import dev.beaw.hoard.core.Place
import dev.beaw.hoard.core.Tile
import dev.beaw.hoard.ui.StatusButton
import dev.beaw.hoard.ui.StatusPage
import dev.beaw.hoard.ui.viewer.LoadedThumbnail
import dev.beaw.hoard.ui.viewer.LocalTileSpots
import kotlinx.coroutines.launch

/** The catalog's sentence for a reason a place could not be read. */
@StringRes
fun GridReason.text(): Int = when (this) {
    GridReason.NoAnswer -> R.string.grid_no_answer
    GridReason.Gone -> R.string.grid_gone
    GridReason.NotAllowed -> R.string.grid_not_allowed
    GridReason.DeviceRevoked -> R.string.grid_device_revoked
    GridReason.SavedQueryWrong -> R.string.grid_saved_query_wrong
    GridReason.Failed -> R.string.grid_failed
}

/** The tiles last read, from position [first]. */
private class TileWindow(val first: Int, val tiles: List<Tile>) {
    fun at(position: Int): Tile = tiles.getOrNull(position - first) ?: Tile.Waiting
}

/**
 * What the area of a place draws (docs/design/android-screens.md,
 * "Tiles", "Reloading and new items" and "A grid's states"): the tiles under the bar
 * and banner, which the first row is padded below by [topPadding], a progress ring or a
 * page in their place, and the "New items" pill under the bar. [barBottom] is where the
 * bar's visible part ends, in pixels from the top, as it slides. The frame draws the
 * connection's pages over all of these.
 */
@Composable
fun GridArea(
    holder: GridHolder,
    missing: MissingThumbnails,
    tileSize: TileSize,
    topPadding: Dp,
    barBottom: () -> Int,
    bottomPadding: Dp,
    onToTop: () -> Unit,
    onOpen: (Place) -> Unit,
    modifier: Modifier = Modifier,
    /** Widens a search that matched nothing to the whole library; the page's button. */
    onSearchEverywhere: () -> Unit = {},
    /** Opens the viewer at the item at this position among the grid's items. */
    onOpenItem: (Long) -> Unit = {},
) {
    val view = holder.view
    val listState = holder.listState
    val scope = rememberCoroutineScope()
    val atTop by remember { derivedStateOf { !listState.canScrollBackward } }
    val mayHaveChanged = view?.state?.mayHaveChanged == true
    LaunchedEffect(holder, atTop) { holder.checkNewItems() }

    Box(modifier.fillMaxSize()) {
        when (val page = view?.page ?: GridPage.Blank) {
            GridPage.Blank -> Unit
            GridPage.Ring -> CircularProgressIndicator(Modifier.align(Alignment.Center).padding(top = topPadding))
            GridPage.EmptyLibrary -> StatusPage(
                R.drawable.image,
                stringResource(R.string.grid_nothing_here_yet),
                Modifier.padding(top = topPadding, bottom = bottomPadding),
                body = stringResource(R.string.grid_add_from_computer),
            )
            GridPage.EmptyInbox -> StatusPage(
                R.drawable.inbox,
                stringResource(R.string.grid_empty_inbox),
                Modifier.padding(top = topPadding, bottom = bottomPadding),
                body = stringResource(R.string.grid_empty_inbox_body),
            )
            is GridPage.EmptyCollection -> StatusPage(
                R.drawable.folder,
                stringResource(R.string.empty_collection),
                Modifier.padding(top = topPadding, bottom = bottomPadding),
                body = stringResource(R.string.empty_collection_body, page.name),
            )
            GridPage.EmptySmartCollection -> StatusPage(
                R.drawable.filter_alt,
                stringResource(R.string.empty_collection),
                Modifier.padding(top = topPadding, bottom = bottomPadding),
                body = stringResource(R.string.empty_smart_collection_body),
            )
            is GridPage.EmptyTag -> StatusPage(
                R.drawable.sell,
                stringResource(R.string.empty_tag),
                Modifier.padding(top = topPadding, bottom = bottomPadding),
                body = stringResource(R.string.empty_tag_body, page.name),
            )
            is GridPage.NoMatches -> StatusPage(
                R.drawable.search,
                stringResource(R.string.search_no_results),
                Modifier.padding(top = topPadding, bottom = bottomPadding),
                body = when (page.place) {
                    null -> stringResource(R.string.search_no_results_library)
                    Place.Inbox -> stringResource(R.string.search_no_results_in, stringResource(R.string.place_inbox))
                    else -> stringResource(R.string.search_no_results_in, page.name.orEmpty())
                },
                first = if (page.place != null) {
                    StatusButton(stringResource(R.string.search_everywhere), tonal = true, onClick = onSearchEverywhere)
                } else {
                    null
                },
            )
            GridPage.NoCollections -> StatusPage(
                R.drawable.folder,
                stringResource(R.string.no_collections),
                Modifier.padding(top = topPadding, bottom = bottomPadding),
                body = stringResource(R.string.no_collections_body),
            )
            GridPage.NoTags -> StatusPage(
                R.drawable.sell,
                stringResource(R.string.no_tags),
                Modifier.padding(top = topPadding, bottom = bottomPadding),
                body = stringResource(R.string.no_tags_body),
            )
            is GridPage.CouldntLoad -> StatusPage(
                R.drawable.warning,
                stringResource(R.string.grid_could_not_load),
                Modifier.padding(top = topPadding, bottom = bottomPadding),
                body = stringResource(page.reason.text()),
                first = if (page.canRetry) StatusButton(stringResource(R.string.try_again)) { holder.reload() } else null,
            )
            GridPage.Grid -> TileGrid(holder, view!!, missing, tileSize, topPadding, barBottom, bottomPadding, onOpen, onOpenItem)
        }
        if (newItemsAction(mayHaveChanged, atTop) == NewItems.ShowPill) {
            val density = LocalDensity.current
            val gap = with(density) { 8.dp.roundToPx() }
            // Never under the status bar, which takes the touches over it: with the bar
            // slid away the pill sits below the status bar.
            val statusBar = WindowInsets.statusBars.getTop(density)
            NewItemsPill(
                Modifier.align(Alignment.TopCenter).offset { IntOffset(0, maxOf(barBottom(), statusBar) + gap) },
                onClick = {
                    holder.reload()
                    onToTop()
                    scope.launch { listState.animateScrollToItem(0) }
                },
            )
        }
    }
}

/** The "New items" pill: filled, fully rounded, 40 dp high. */
@Composable
private fun NewItemsPill(modifier: Modifier, onClick: () -> Unit) {
    Button(onClick, modifier.height(40.dp), contentPadding = PaddingValues(horizontal = 16.dp)) {
        Icon(painterResource(R.drawable.arrow_upward), null, Modifier.size(18.dp))
        Spacer(Modifier.width(8.dp))
        Text(stringResource(R.string.new_items))
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun TileGrid(
    holder: GridHolder,
    view: GridView,
    missing: MissingThumbnails,
    tileSize: TileSize,
    topPadding: Dp,
    barBottom: () -> Int,
    bottomPadding: Dp,
    onOpen: (Place) -> Unit,
    onOpenItem: (Long) -> Unit,
) {
    val state = view.state
    val children = (state.childrenCount ?: 0uL).coerceAtMost(Int.MAX_VALUE.toULong()).toInt()
    val itemCount = (state.itemCount ?: 0uL).coerceAtMost(Int.MAX_VALUE.toULong()).toInt()
    val listState = holder.listState
    val pull = rememberPullToRefreshState()
    PullToRefreshBox(
        isRefreshing = holder.pulling,
        onRefresh = holder::refresh,
        state = pull,
        indicator = {
            PullToRefreshDefaults.Indicator(
                state = pull,
                isRefreshing = holder.pulling,
                modifier = Modifier.align(Alignment.TopCenter).offset { IntOffset(0, barBottom()) },
            )
        },
    ) {
        BoxWithConstraints(Modifier.fillMaxSize()) {
            val density = LocalDensity.current
            val columns = gridColumns(maxWidth.value, tileSize)
            val gapPx = with(density) { TILE_GAP_DP.dp.toPx() }
            val tilePx = ((constraints.maxWidth - gapPx * (columns - 1)) / columns).toInt()
            var window by remember { mutableStateOf(TileWindow(0, emptyList())) }
            // A place opened at a position is scrolled to it before the first frame, and a
            // turn that changes the folder tiles across keeps the tile in view.
            SideEffect { holder.settle(children, columns)?.let { listState.requestScrollToItem(it) } }
            // The tiles in view are what the core reads, and what it has read of them is
            // asked for again when it says a loaded tile changed.
            LaunchedEffect(holder, children, columns) {
                snapshotFlow {
                    val shown = listState.layoutInfo.visibleItemsInfo
                    Triple(shown.firstOrNull()?.index ?: -1, shown.lastOrNull()?.index ?: -1, holder.view?.state?.tilesVersion)
                }.collect { (first, last, _) ->
                    if (first >= 0) {
                        val (position, count) = positionsShown(first, last, children, columns)
                        holder.logic.show(position, count)
                        window = TileWindow(position, holder.logic.tiles(position, count))
                    }
                }
            }
            LazyVerticalGrid(
                columns = MostSizeCells(tileSize),
                modifier = Modifier.fillMaxSize(),
                state = listState,
                contentPadding = PaddingValues(top = topPadding, bottom = bottomPadding),
                verticalArrangement = Arrangement.spacedBy(TILE_GAP_DP.dp),
                horizontalArrangement = Arrangement.spacedBy(TILE_GAP_DP.dp),
            ) {
                // The folder tiles come first, in the item tiles' columns, then a filler that
                // spans the rest of their last row so the items begin on a new row.
                items(children) { position ->
                    FolderTile((window.at(position) as? Tile.Child)?.child, tilePx, onOpen)
                }
                if (fillerAfter(children, columns) == 1) {
                    item(span = { GridItemSpan(maxLineSpan - children % maxLineSpan) }) { Spacer(Modifier.height(0.dp)) }
                }
                items(itemCount) { index ->
                    TileView(window.at(children + index), tilePx, holder.library, missing, holder.thumbnailFailures, holder.reloads, holder.tokenless) {
                        onOpenItem(index.toLong())
                    }
                }
            }
            ScrollHandle(
                holder, state, children, itemCount, columns, constraints.maxWidth,
                with(density) { TILE_GAP_DP.dp.roundToPx() }, topPadding, bottomPadding,
            )
        }
    }
}

/**
 * A folder tile: the item tiles' square on the tinted well with 4 dp corners, the icon, the
 * name on one line and "86 items" beneath, in the style of [folderStyle] for its width. An
 * empty well until its child is read.
 */
@Composable
private fun FolderTile(child: GridChild?, tilePx: Int, onOpen: (Place) -> Unit) {
    val tileDp = with(LocalDensity.current) { tilePx.toDp().value.toInt() }
    val style = folderStyle(tileDp)
    Column(
        Modifier
            .fillMaxWidth()
            .aspectRatio(1f)
            .clip(RoundedCornerShape(4.dp))
            .background(MaterialTheme.colorScheme.surfaceContainerHigh)
            .then(if (child != null) Modifier.clickable { onOpen(placeOfChild(child)) } else Modifier)
            .padding(style.paddingDp.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.Center,
    ) {
        if (child == null) return@Column
        val icon = when (folderIcon(child.kind)) {
            FolderIcon.Folder -> R.drawable.folder
            FolderIcon.SmartFolder -> R.drawable.filter_alt
            FolderIcon.Tag -> R.drawable.sell
        }
        val body = style.text == FolderText.Body
        Icon(painterResource(icon), null, Modifier.size(style.iconDp.dp), tint = MaterialTheme.colorScheme.onSurfaceVariant)
        Spacer(Modifier.height(4.dp))
        Text(
            child.name,
            style = if (body) MaterialTheme.typography.bodyLarge else MaterialTheme.typography.labelLarge,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            textAlign = TextAlign.Center,
        )
        child.itemCount?.let { count ->
            val n = count.coerceAtMost(Int.MAX_VALUE.toULong()).toInt()
            Text(
                pluralStringResource(R.plurals.folder_items, n, n),
                style = if (body) MaterialTheme.typography.bodySmall else MaterialTheme.typography.labelSmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
    }
}

/**
 * A tile: the well, with its item's thumbnail and badge once loaded. A tap opens the item in
 * the viewer, which grows from where the tile tells [LocalTileSpots] it is.
 */
@Composable
private fun TileView(tile: Tile, tilePx: Int, library: String, missing: MissingThumbnails, failures: ThumbnailFailures, reloads: Int, tokenless: Int, onOpen: () -> Unit) {
    val item = (tile as? Tile.Item)?.item
    val speech = if (item != null) tileDescription(item) else null
    val spots = LocalTileSpots.current
    val owner = remember { Any() }
    if (item != null && spots != null) {
        DisposableEffect(item.id) { onDispose { spots.remove(item.id, owner) } }
    }
    Box(
        Modifier
            .fillMaxWidth()
            .aspectRatio(1f)
            .then(
                if (item != null && spots != null) {
                    Modifier.onGloballyPositioned { spots.place(item.id, owner, Rect(it.positionInWindow(), it.size.toSize())) }
                } else {
                    Modifier
                },
            )
            .clip(RoundedCornerShape(4.dp))
            .background(MaterialTheme.colorScheme.surfaceContainerHigh)
            .then(if (speech != null) Modifier.semantics(mergeDescendants = true) { contentDescription = speech } else Modifier)
            .then(if (item != null) Modifier.clickable(onClick = onOpen) else Modifier),
    ) {
        if (item != null) {
            Thumbnail(item, tilePx, library, missing, failures, reloads, tokenless, owner)
            badgeOf(item)?.let { Badge(it) }
        }
    }
}

/** What a screen reader says for [item]: its title, then its kind and length if not a still image. */
@Composable
private fun tileDescription(item: GridItem): String {
    val title = item.title ?: stringResource(R.string.tile_untitled)
    return when (val speech = speechOf(item)) {
        is TileSpeech.Video ->
            speech.lengthMs?.let { stringResource(R.string.tile_video, title, lengthText(it)) }
                ?: stringResource(R.string.tile_video_unknown_length, title)
        is TileSpeech.Sound ->
            speech.lengthMs?.let { stringResource(R.string.tile_sound, title, lengthText(it)) }
                ?: stringResource(R.string.tile_sound_unknown_length, title)
        TileSpeech.Animation -> stringResource(R.string.tile_animation, title)
        is TileSpeech.Pages -> pluralStringResource(R.plurals.tile_pages, speech.count.toInt(), title, speech.count.toInt())
        TileSpeech.Plain -> title
    }
}

/**
 * The thumbnail fitted whole, or the kind's icon when the item has none or the library
 * answered 404 for it (never asked for again), or `broken_image` for any other failure,
 * until the grid's next reload ([reloads]).
 */
@Composable
private fun BoxScope.Thumbnail(item: GridItem, tilePx: Int, library: String, missing: MissingThumbnails, failures: ThumbnailFailures, reloads: Int, tokenless: Int, owner: Any) {
    val spots = LocalTileSpots.current
    val request = remember(item.thumbnail, tilePx) { item.thumbnail?.let { thumbnailRequest(it, tilePx) } }
    val file = request?.let { pictureKey(library, it.url) }
    val context = LocalContext.current
    val held = remember(file) { HeldPicture<ImageRequest>() }
    val drawn = request?.let {
        held.of(Ask(it.asked(), tokenless)) { ask -> pictureRequest(context, library, ask.asked, held::newest).build() }
    }
    var notFound by remember(file) { mutableStateOf(false) }
    // The failure is kept with the grid, so a tile scrolled off and back does not ask again.
    var failedNow by remember(drawn?.first, reloads) { mutableStateOf(false) }
    when {
        file == null || drawn == null || notFound || missing.isMissing(file) -> Glyph(kindIcon(item.kind).drawable)
        !held.shown && (failedNow || failures.failed(file, drawn.first, reloads)) -> Glyph(R.drawable.broken_image)
        // A new request while nothing is shown is a new picture: Coil does not compare headers.
        else -> key(drawn.first) {
            AsyncImage(
                model = drawn.second,
                contentDescription = null,
                modifier = Modifier.fillMaxSize(),
                contentScale = ContentScale.Fit,
                onSuccess = { success ->
                    held.shown = true
                    val image = success.result.image
                    spots?.loaded(item.id, owner, LoadedThumbnail(success.result.memoryCacheKey, image.width, image.height))
                },
                onError = { error ->
                    // Without the token it may be any machine that answers: nothing is concluded.
                    val sent = error.result.request.sent ?: drawn.first
                    if (sent.asked.authorized && (error.result.throwable as? HttpException)?.response?.code == 404) {
                        missing.markMissing(file)
                        notFound = true
                    } else {
                        failures.fail(file, sent, reloads)
                        failedNow = true
                    }
                },
            )
        }
    }
}

@get:DrawableRes
private val KindIcon.drawable: Int
    get() = when (this) {
        KindIcon.Image -> R.drawable.image
        KindIcon.Video -> R.drawable.videocam
        KindIcon.Sound -> R.drawable.music_note
        KindIcon.Missing -> R.drawable.broken_image
    }

/** An icon in the middle of the well. */
@Composable
private fun BoxScope.Glyph(@DrawableRes icon: Int) {
    Icon(
        painterResource(icon),
        null,
        Modifier.align(Alignment.Center).size(32.dp),
        tint = MaterialTheme.colorScheme.onSurfaceVariant,
    )
}

/** A dark translucent pill, bottom start, with a white icon and the length or count. */
@Composable
private fun BoxScope.Badge(badge: TileBadge) {
    val (icon, text) = when (badge) {
        is TileBadge.Video -> R.drawable.play_arrow to lengthText(badge.lengthMs)
        is TileBadge.Sound -> R.drawable.music_note to lengthText(badge.lengthMs)
        is TileBadge.Pages -> R.drawable.content_copy to badge.count.toString()
        TileBadge.Animation -> R.drawable.gif to null
    }
    Row(
        Modifier
            .align(Alignment.BottomStart)
            .padding(4.dp)
            .background(Color.Black.copy(alpha = 0.6f), CircleShape)
            .padding(horizontal = 6.dp, vertical = 2.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Icon(painterResource(icon), null, Modifier.size(16.dp), tint = Color.White)
        if (text != null) {
            Spacer(Modifier.width(2.dp))
            Text(text, color = Color.White, style = MaterialTheme.typography.labelSmall)
        }
    }
}
