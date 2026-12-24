package dev.beaw.hoard.ui.pairing

import androidx.activity.compose.BackHandler
import androidx.annotation.DrawableRes
import androidx.annotation.StringRes
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import dev.beaw.hoard.R
import dev.beaw.hoard.ui.PairingColumn

/**
 * A page for a pairing that did not work ([docs/design/android-screens.md], "When
 * pairing does not work"). [onTryAgain] is null where trying again cannot help;
 * [elsewhere] is the label of the other button, which [onElsewhere] answers.
 */
@Composable
fun PairingProblemScreen(
    problem: Problem,
    origin: PairingOrigin,
    retrying: Boolean,
    openSettings: Boolean,
    blockBack: Boolean,
    hasCamera: Boolean,
    onTryAgain: (() -> Unit)?,
    onElsewhere: () -> Unit,
    onBack: () -> Unit,
) {
    BackHandler(enabled = blockBack) {}
    @DrawableRes val icon: Int
    val title: String
    val body: String
    // A page whose only button is no way forward has it as a text button.
    var elsewhereFilled = false
    @StringRes var tryAgain = R.string.try_again
    when (problem) {
        Problem.Used -> {
            icon = R.drawable.warning; elsewhereFilled = true
            title = stringResource(R.string.code_unusable_title)
            body = stringResource(R.string.code_used_body)
        }
        Problem.Expired -> {
            icon = R.drawable.warning; elsewhereFilled = true
            title = stringResource(R.string.code_unusable_title)
            body = stringResource(R.string.code_expired_body)
        }
        Problem.NotHoards -> {
            icon = R.drawable.warning; elsewhereFilled = true
            title = stringResource(R.string.code_unusable_title)
            body = stringResource(R.string.code_not_hoards_body)
        }
        is Problem.NoAnswer -> {
            icon = R.drawable.cloud_off
            title = stringResource(R.string.no_answer_title)
            body = stringResource(R.string.no_answer_body, placeOf(addressesInWords(problem.addresses)))
        }
        is Problem.LocalNetwork -> {
            val where = addressInWords(problem.address)
            icon = R.drawable.cloud_off
            title = stringResource(R.string.local_network_title)
            body = stringResource(
                R.string.local_network_body,
                problem.library ?: stringResource(R.string.library_address, where.host, where.port),
            )
            tryAgain = if (openSettings) R.string.open_settings else R.string.allow
        }
        is Problem.UpdateApp -> {
            icon = R.drawable.update
            title = stringResource(R.string.update_app_title)
            body = stringResource(R.string.update_app_body, problem.library)
        }
        is Problem.UpdateServer -> {
            icon = R.drawable.update
            title = problem.library?.let { stringResource(R.string.update_server_title, it) }
                ?: stringResource(R.string.update_server_unnamed_title)
            body = stringResource(R.string.update_server_body)
        }
        is Problem.NameTaken -> {
            icon = R.drawable.person
            title = stringResource(R.string.name_taken_title, problem.userName)
            body = stringResource(R.string.name_taken_body, problem.library)
        }
        Problem.Failed -> {
            icon = R.drawable.warning
            title = stringResource(R.string.couldnt_pair_title)
            body = stringResource(R.string.couldnt_pair_body)
        }
        Problem.Storage -> {
            // The code is spent, so there is no trying again.
            icon = R.drawable.warning; elsewhereFilled = true
            title = stringResource(R.string.couldnt_pair_title)
            body = stringResource(R.string.couldnt_save_pairing_body)
        }
    }
    @StringRes val elsewhere =
        if (origin == PairingOrigin.Link || (origin == PairingOrigin.External && !hasCamera)) R.string.try_another_link else R.string.scan_another_code

    Scaffold(topBar = { PairingTopBar(null, onBack, backEnabled = !blockBack) }) { padding ->
        PairingColumn(Modifier.padding(padding)) {
            Column(
                Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(24.dp),
                horizontalAlignment = Alignment.CenterHorizontally,
                verticalArrangement = Arrangement.Center,
            ) {
                Icon(painterResource(icon), null, Modifier.size(48.dp), tint = MaterialTheme.colorScheme.outline)
                Spacer(Modifier.height(16.dp))
                Text(title, style = MaterialTheme.typography.headlineSmall, textAlign = TextAlign.Center)
                Spacer(Modifier.height(8.dp))
                Text(body, style = MaterialTheme.typography.bodyLarge, textAlign = TextAlign.Center)
                Spacer(Modifier.height(24.dp))
                if (onTryAgain != null) {
                    Button(onClick = onTryAgain, enabled = !retrying) {
                        if (retrying) {
                            CircularProgressIndicator(Modifier.size(20.dp), strokeWidth = 2.dp)
                        } else {
                            Text(stringResource(tryAgain))
                        }
                    }
                    TextButton(onClick = onElsewhere, enabled = !retrying) { Text(stringResource(elsewhere)) }
                } else if (elsewhereFilled) {
                    Button(onClick = onElsewhere) { Text(stringResource(elsewhere)) }
                } else {
                    TextButton(onClick = onElsewhere) { Text(stringResource(elsewhere)) }
                }
            }
        }
    }
}

/** The addresses as the no-answer page says them: the hosts joined by "or", the port once when they share it. */
@Composable
private fun placeOf(addresses: AddressesInWords): String {
    val shared = addresses.sharedPort
    val each = if (shared != null) {
        addresses.each.map { it.host }
    } else {
        addresses.each.map { stringResource(R.string.library_address, it.host, it.port) }
    }
    val join = if (shared != null) R.string.address_or else R.string.address_or_apart
    var place = each.firstOrNull().orEmpty()
    for (next in each.drop(1)) place = stringResource(join, place, next)
    return if (shared != null) stringResource(R.string.library_address, place, shared) else place
}
