package dev.beaw.hoard.ui

import android.content.Intent
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.viewModels
import androidx.lifecycle.viewmodel.initializer
import androidx.lifecycle.viewmodel.viewModelFactory
import dev.beaw.hoard.HoardApplication
import dev.beaw.hoard.ui.pairing.LinkViewModel
import dev.beaw.hoard.ui.pairing.pairingOver
import dev.beaw.hoard.ui.theme.HoardTheme

/**
 * The app's one activity, drawn edge to edge (docs/design/android-screens.md, "The
 * window"). A `hoard://pair` link opened from another app reaches [LinkViewModel], here
 * at launch and, the activity being single-task, through [onNewIntent] when running.
 */
class MainActivity : ComponentActivity() {
    private val link: LinkViewModel by viewModels {
        viewModelFactory {
            initializer { LinkViewModel(pairingOver((application as HoardApplication).core)) }
        }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        enableEdgeToEdge()
        super.onCreate(savedInstanceState)
        val core = (application as HoardApplication).core
        // A restored activity was handed its link already.
        if (savedInstanceState == null) open(intent)
        setContent {
            HoardTheme { HoardNavigation(core, link) }
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        open(intent)
    }

    private fun open(intent: Intent) {
        // A relaunch from Recents carries the link it was first opened with.
        if (intent.flags and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY != 0) return
        if (intent.action == Intent.ACTION_VIEW) intent.dataString?.let(link::open)
    }
}
