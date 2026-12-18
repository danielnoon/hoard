package dev.beaw.hoard.ui

import android.content.Intent
import android.os.Bundle
import android.view.View
import android.view.ViewTreeObserver
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts
import androidx.activity.viewModels
import androidx.lifecycle.createSavedStateHandle
import androidx.lifecycle.lifecycleScope
import androidx.lifecycle.viewmodel.initializer
import androidx.lifecycle.viewmodel.viewModelFactory
import dev.beaw.hoard.HoardApplication
import dev.beaw.hoard.core.HoardCore
import dev.beaw.hoard.net.ACCESS_LOCAL_NETWORK
import dev.beaw.hoard.net.showOpenSettings
import dev.beaw.hoard.ui.library.ForgetViewModel
import dev.beaw.hoard.ui.library.forgetOver
import dev.beaw.hoard.ui.pairing.LinkViewModel
import dev.beaw.hoard.ui.pairing.pairingOver
import dev.beaw.hoard.ui.theme.HoardTheme
import kotlinx.coroutines.launch

/**
 * The app's one activity, drawn edge to edge (docs/design/android-screens.md, "The
 * window"). A `hoard://pair` link opened from another app reaches [LinkViewModel], here
 * at launch and, the activity being single-task, through [onNewIntent] when running.
 */
class MainActivity : ComponentActivity() {
    /** Set once the core is made, before any ViewModel that reads it is first touched. */
    private lateinit var core: HoardCore

    private val link: LinkViewModel by viewModels {
        viewModelFactory {
            initializer {
                LinkViewModel(
                    createSavedStateHandle(),
                    pairingOver(core, applicationContext),
                    asker::ask,
                )
            }
        }
    }

    private val notices: NoticeViewModel by viewModels()

    private val forgetting: ForgetViewModel by viewModels {
        viewModelFactory {
            initializer { ForgetViewModel(forgetOver(core)) }
        }
    }

    private val asker get() = (application as HoardApplication).localNetworkAsker

    private val permission =
        registerForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
            // Android shows no prompt once it has been refused twice, and the rationale is
            // false before any refusal too, so it counts only after it was true once.
            val rationale = shouldShowRequestPermissionRationale(ACCESS_LOCAL_NETWORK)
            val prefs = getSharedPreferences("local-network", MODE_PRIVATE)
            val seen = prefs.getBoolean("rationale-seen", false)
            if (rationale && !seen) prefs.edit().putBoolean("rationale-seen", true).apply()
            asker.openSettings = showOpenSettings(!granted, rationale, seen)
            asker.onResult(granted)
        }

    private val launcher: () -> Unit = { permission.launch(ACCESS_LOCAL_NETWORK) }

    override fun onCreate(savedInstanceState: Bundle?) {
        enableEdgeToEdge()
        super.onCreate(savedInstanceState)
        asker.attach(launcher)
        val startup = (application as HoardApplication).coreStartup
        // Android's splash screen stays up until the core, made off the main thread, is.
        val content = findViewById<View>(android.R.id.content)
        content.viewTreeObserver.addOnPreDrawListener(object : ViewTreeObserver.OnPreDrawListener {
            override fun onPreDraw(): Boolean {
                if (!startup.ready) return false
                content.viewTreeObserver.removeOnPreDrawListener(this)
                return true
            }
        })
        lifecycleScope.launch {
            // A failure to make the core is thrown here, on the main thread, and ends the app.
            core = startup.await()
            // A restored activity was handed its link already.
            if (savedInstanceState == null) open(intent)
            setContent {
                HoardTheme { HoardNavigation(core, link, notices, forgetting.forgetter) }
            }
        }
    }

    override fun onStart() {
        super.onStart()
        asker.started(launcher)
    }

    override fun onStop() {
        asker.stopped(launcher)
        super.onStop()
    }

    override fun onDestroy() {
        asker.detach(launcher, finishing = isFinishing)
        super.onDestroy()
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        // Before the core is made the newest intent waits: onCreate's block opens it.
        if (::core.isInitialized) open(intent)
    }

    private fun open(intent: Intent) {
        // A relaunch from Recents carries the link it was first opened with.
        if (intent.flags and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY != 0) return
        if (intent.action == Intent.ACTION_VIEW) intent.dataString?.let { link.open(it) }
    }
}
