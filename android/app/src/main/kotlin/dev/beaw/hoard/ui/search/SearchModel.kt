// What typing needs from the app's grids and core, kept across a turn
// (docs/design/android.md, "Screen state").
package dev.beaw.hoard.ui.search

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import dev.beaw.hoard.core.GridState
import dev.beaw.hoard.core.HoardCore
import dev.beaw.hoard.core.Place
import dev.beaw.hoard.core.RecentSearch
import dev.beaw.hoard.core.TextUnits
import dev.beaw.hoard.ui.grid.GridHolder
import dev.beaw.hoard.ui.grid.GridsViewModel
import kotlinx.coroutines.flow.Flow

/** [SearchSource] over the app's grids: a search's grid is made in the shown [library]. */
class GridsSearchSource(private val grids: GridsViewModel) : SearchSource {
    /** The shown library, told by the frame. */
    @Volatile
    var library: String? = null

    override fun begin(place: Place, text: String, everywhere: Boolean): PendingSearch? {
        val library = library ?: return null
        val (id, holder) = grids.searchHolder(library, place, text, everywhere) ?: return null
        return HolderSearch(grids, id, holder)
    }

    override fun recent(): List<RecentSearch> = grids.recentSearches()

    override fun forget() = grids.forgetSearches()
}

private class HolderSearch(
    private val grids: GridsViewModel,
    override val id: Long,
    private val holder: GridHolder,
) : PendingSearch {
    override fun states(): Flow<GridState> = holder.logic.states()

    override fun keep() {
        holder.logic.keepSearch()
    }

    override fun discard() = grids.discard(id)
}

/** The typing logic, which outlives a turn of the device. */
class SearchViewModel(core: HoardCore, grids: GridsViewModel) : ViewModel() {
    private val editor = core.queryEditor(TextUnits.UTF16)
    val source = GridsSearchSource(grids)
    val logic = SearchLogic(CoreQueryText(editor), source, viewModelScope)

    override fun onCleared() {
        // What is out is dropped and the core's editor is let go.
        logic.close()
        editor.close()
    }
}
