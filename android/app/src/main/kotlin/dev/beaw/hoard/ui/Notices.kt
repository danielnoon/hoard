package dev.beaw.hoard.ui

import android.content.Context
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.lifecycle.ViewModel
import dev.beaw.hoard.R

/** Something to tell the person once, on whichever screen is shown when it is said. */
sealed interface Notice {
    /** A library was forgotten here but could not be told. */
    data class ForgetNotTold(val library: String) : Notice

    /** Forgetting a library did not work. */
    data class ForgetFailed(val library: String) : Notice
}

fun Notice.text(context: Context): String = when (this) {
    is Notice.ForgetNotTold -> context.getString(R.string.forget_not_told, library)
    is Notice.ForgetFailed -> context.getString(R.string.forget_failed, library)
}

/**
 * The one pending [Notice], scoped to the activity so it outlives the screen that set it:
 * forgetting the last library leaves for the first pairing screen, which shows what the
 * forgetting could not say before it went. `HoardNavigation` shows it and clears it once the snackbar is gone, so a turn mid-way shows it again.
 */
class NoticeViewModel : ViewModel() {
    var notice by mutableStateOf<Notice?>(null)
        private set

    fun post(notice: Notice) {
        this.notice = notice
    }

    /** [notice] was said; a newer one is not touched. */
    fun consume(notice: Notice) {
        if (this.notice == notice) this.notice = null
    }
}
