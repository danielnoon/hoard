package dev.beaw.hoard.ui.about

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import kotlinx.coroutines.flow.launchIn
import kotlinx.coroutines.flow.onEach

/** The library About shows a row for, kept across rotation. */
class AboutViewModel(logic: AboutLogic) : ViewModel() {
    var library by mutableStateOf(logic.initial())
        private set

    init {
        logic.states().onEach { library = it }.launchIn(viewModelScope)
    }
}
