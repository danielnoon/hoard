package dev.beaw.hoard.ui

import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import dev.beaw.hoard.HoardApplication
import dev.beaw.hoard.ui.theme.HoardTheme

/** The app's one activity, drawn edge to edge (docs/design/android-screens.md, "The window"). */
class MainActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        enableEdgeToEdge()
        super.onCreate(savedInstanceState)
        val core = (application as HoardApplication).core
        setContent {
            HoardTheme { HoardNavigation(core) }
        }
    }
}
