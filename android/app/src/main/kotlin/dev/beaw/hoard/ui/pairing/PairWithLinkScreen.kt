package dev.beaw.hoard.ui.pairing

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.platform.LocalClipboard
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.unit.dp
import dev.beaw.hoard.R
import dev.beaw.hoard.core.pairingLinkAddress
import dev.beaw.hoard.ui.PairingColumn
import kotlinx.coroutines.launch

/** A pairing screen's top bar: the back arrow and, when there is one, a title. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun PairingTopBar(title: String?, onBack: () -> Unit, backEnabled: Boolean = true) {
    TopAppBar(
        title = { if (title != null) Text(title) },
        navigationIcon = {
            IconButton(onClick = onBack, enabled = backEnabled) {
                Icon(painterResource(R.drawable.arrow_back), stringResource(R.string.back))
            }
        },
    )
}

/**
 * Pair with a link ([docs/design/android-screens.md], "Pair with a link"). [onContinue]
 * gets the text once it is a pairing link; the screen shows a ring while [looking].
 */
@Composable
fun PairWithLinkScreen(looking: Boolean, onContinue: (String) -> Unit, onBack: () -> Unit) {
    var text by rememberSaveable { mutableStateOf("") }
    var showError by rememberSaveable { mutableStateOf(false) }
    val isLink = remember(text) { pairingLinkAddress(text) != null }
    val focus = remember { FocusRequester() }
    val keyboard = LocalSoftwareKeyboardController.current
    val clipboard = LocalClipboard.current
    val context = LocalContext.current
    val scope = rememberCoroutineScope()

    val go = {
        keyboard?.hide()
        onContinue(text)
    }

    LaunchedEffect(Unit) {
        focus.requestFocus()
        keyboard?.show()
    }

    Scaffold(topBar = { PairingTopBar(stringResource(R.string.pair_with_a_link), onBack) }) { padding ->
        PairingColumn(Modifier.padding(padding)) {
            Column(
                Modifier.fillMaxSize().imePadding().verticalScroll(rememberScrollState())
                    .padding(horizontal = 16.dp, vertical = 8.dp),
                verticalArrangement = Arrangement.spacedBy(16.dp),
            ) {
                OutlinedTextField(
                    value = text,
                    onValueChange = {
                        text = it
                        showError = false
                    },
                    modifier = Modifier.fillMaxWidth().focusRequester(focus),
                    readOnly = looking,
                    singleLine = true,
                    label = { Text(stringResource(R.string.pairing_link_label)) },
                    supportingText = {
                        Text(
                            stringResource(
                                if (showError) R.string.pairing_link_error else R.string.pairing_link_hint,
                            ),
                        )
                    },
                    isError = showError,
                    trailingIcon = {
                        IconButton(
                            enabled = !looking,
                            onClick = {
                                scope.launch {
                                    val pasted = clipboard.getClipEntry()?.clipData
                                        ?.takeIf { it.itemCount > 0 }
                                        ?.getItemAt(0)?.coerceToText(context)?.toString()
                                    if (pasted != null) {
                                        text = pasted
                                        showError = pairingLinkAddress(pasted) == null
                                    }
                                }
                            },
                        ) {
                            Icon(
                                painterResource(R.drawable.content_paste),
                                stringResource(R.string.paste),
                            )
                        }
                    },
                    keyboardOptions = KeyboardOptions(imeAction = ImeAction.Done),
                    keyboardActions = KeyboardActions(
                        onDone = {
                            if (isLink) go() else showError = true
                        },
                    ),
                )
                Button(
                    onClick = go,
                    enabled = isLink && !looking,
                    modifier = Modifier.align(Alignment.End),
                ) {
                    if (looking) {
                        CircularProgressIndicator(Modifier.size(20.dp), strokeWidth = 2.dp)
                    } else {
                        Text(stringResource(R.string.continue_pairing))
                    }
                }
            }
        }
    }
}
