package dev.beaw.hoard.ui.grid

import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.ui.unit.Density

/**
 * As few columns as keep a tile at or under [size], the tiles sharing the width evenly
 * (docs/design/android-screens.md, "Tiles"). `GridCells.Adaptive` does the opposite: a
 * least size, not a greatest.
 */
data class MostSizeCells(val size: TileSize) : GridCells {
    override fun Density.calculateCrossAxisCellSizes(availableSize: Int, spacing: Int): List<Int> =
        sharedWidths(availableSize, spacing, gridColumns(availableSize / density, size))
}

/** [columns] widths that, with [spacing] between them, fill [available] pixels. */
fun sharedWidths(available: Int, spacing: Int, columns: Int): List<Int> {
    val usable = (available - spacing * (columns - 1)).coerceAtLeast(0)
    return List(columns) { usable / columns + if (it < usable % columns) 1 else 0 }
}
