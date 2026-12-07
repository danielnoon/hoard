package dev.beaw.hoard.spike

import android.content.Intent
import android.os.Bundle
import android.util.Log
import androidx.activity.ComponentActivity
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.compose.setContent
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.Button
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp

class MainActivity : ComponentActivity() {
    private var tailscale by mutableStateOf("http://100.86.205.45:8787")
    private var lan by mutableStateOf("http://192.168.0.141:8787")

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        setContent {
            MaterialTheme {
                Surface(Modifier.fillMaxSize()) {
                    Screen(
                        tailscale = tailscale,
                        lan = lan,
                        onTailscale = { tailscale = it },
                        onLan = { lan = it },
                        onRun = { Spike.start(this, tailscale, lan, null, 60) },
                    )
                }
            }
        }
        handle(intent)
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        handle(intent)
    }

    // adb shell am start -n dev.beaw.hoard.spike/.MainActivity --ez run true
    //   [--es tailscale URL] [--es lan URL] [--es only id,id] [--ei seconds N]
    private fun handle(intent: Intent) {
        intent.getStringExtra("tailscale")?.let { tailscale = it }
        intent.getStringExtra("lan")?.let { lan = it }
        if (!intent.getBooleanExtra("run", false)) return
        val only = intent.getStringExtra("only")?.split(",")?.toSet()
        val seconds = intent.getIntExtra("seconds", 60)
        Log.i(TAG, "RUN START tailscale=$tailscale lan=$lan only=$only seconds=$seconds")
        Spike.start(this, tailscale, lan, only, seconds)
    }
}

@Composable
private fun Screen(
    tailscale: String,
    lan: String,
    onTailscale: (String) -> Unit,
    onLan: (String) -> Unit,
    onRun: () -> Unit,
) {
    val checks by Spike.checks.collectAsState()
    var permissionAnswer by rememberSaveable { mutableStateOf("") }
    val askPermission = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
        permissionAnswer = if (granted) "granted" else "denied"
        Log.i(TAG, "PERMISSION $LOCAL_NETWORK_PERMISSION $permissionAnswer")
    }
    Column(Modifier.safeDrawingPadding().padding(12.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Text("Hoard spike", style = MaterialTheme.typography.titleLarge)
        OutlinedTextField(tailscale, onTailscale, Modifier.fillMaxWidth(), label = { Text("Server over Tailscale") }, singleLine = true)
        OutlinedTextField(lan, onLan, Modifier.fillMaxWidth(), label = { Text("Server on the LAN") }, singleLine = true)
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            Button(onRun) { Text("Run checks") }
            OutlinedButton({ askPermission.launch(LOCAL_NETWORK_PERMISSION) }) {
                Text(if (permissionAnswer.isEmpty()) "Ask local-network permission" else "Permission $permissionAnswer")
            }
        }
        LazyColumn {
            items(checks, key = { it.id }) { check ->
                Column(Modifier.fillMaxWidth().padding(vertical = 6.dp)) {
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        Text(
                            check.state.name,
                            color = when (check.state) {
                                State.PASS -> Color(0xFF1B7F3B)
                                State.FAIL -> Color(0xFFB3261E)
                                State.INFO -> Color(0xFF1F5FBF)
                                else -> Color.Gray
                            },
                            fontWeight = FontWeight.Bold,
                        )
                        Text(check.title, fontWeight = FontWeight.Medium)
                    }
                    if (check.detail.isNotEmpty()) {
                        Text(check.detail, style = MaterialTheme.typography.bodySmall)
                    }
                }
                HorizontalDivider()
            }
        }
    }
}
