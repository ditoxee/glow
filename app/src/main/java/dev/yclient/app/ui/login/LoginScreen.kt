package dev.yclient.app.ui.login

import android.content.Intent
import android.content.Context
import android.content.ActivityNotFoundException
import android.net.Uri
import android.widget.Toast
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.systemBarsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewmodel.compose.viewModel
import dev.yclient.app.R
import dev.yclient.app.app.LocalAppGraph
import dev.yclient.app.data.auth.SessionState
import dev.yclient.app.data.yandex.DeviceCode
import dev.yclient.app.ui.components.FilledPillButton
import dev.yclient.app.ui.components.PlainIconButton
import dev.yclient.app.ui.theme.YColors
import dev.yclient.app.ui.theme.YDimens
import dev.yclient.app.ui.theme.YType

/** Вход в Яндекс Музыку с подтверждением кода в браузере. */
@Composable
fun LoginScreen(onBack: () -> Unit) {
    val graph = LocalAppGraph.current
    val context = LocalContext.current
    val viewModel = viewModel { LoginViewModel(graph.session) { graph.deviceAuth } }
    val state by viewModel.state.collectAsStateWithLifecycle()
    val session by graph.session.state.collectAsStateWithLifecycle()
    val isConfigured = graph.deviceAuth.isConfigured
    val code = state.deviceCode
    LaunchedEffect(session) { if (session is SessionState.SignedIn) onBack() }
    LaunchedEffect(isConfigured, session) {
        if (isConfigured && session == SessionState.SignedOut) viewModel.startOnEntry()
    }
    LaunchedEffect(code) {
        if (code != null && viewModel.shouldOpenBrowser(code)) openDevicePage(context, code)
    }
    DisposableEffect(viewModel) {
        onDispose { viewModel.cancelDeviceLogin() }
    }
    Column(
        modifier =
            Modifier
                .fillMaxSize()
                .background(YColors.Surface)
                .systemBarsPadding()
                .verticalScroll(rememberScrollState())
                .padding(YDimens.ScreenPadding),
        verticalArrangement = Arrangement.spacedBy(YDimens.Grid * 2),
    ) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            PlainIconButton(R.drawable.ic_chevron_left, stringResource(R.string.cd_back), onBack)
            Text(stringResource(R.string.login_title), style = YType.ScreenTitle)
        }
        DeviceLoginSection(state, isConfigured, viewModel)
        state.error?.let { Text(stringResource(R.string.login_error_failed, it), style = YType.Meta) }
    }
}

@Composable
private fun DeviceLoginSection(state: LoginUiState, isConfigured: Boolean, viewModel: LoginViewModel) {
    val code = state.deviceCode
    when {
        code != null -> DeviceCodeInfo(code, onCancel = viewModel::cancelDeviceLogin)
        state.isBusy -> CircularProgressIndicator(color = YColors.Ink)
        !isConfigured -> Text(stringResource(R.string.login_device_not_configured), style = YType.Meta)
        else ->
            FilledPillButton(
                stringResource(R.string.login_device_button),
                R.drawable.ic_play,
                viewModel::startDeviceLogin,
                Modifier.fillMaxWidth(),
            )
    }
}

@Composable
private fun DeviceCodeInfo(code: DeviceCode, onCancel: () -> Unit) {
    val context = LocalContext.current
    Text(stringResource(R.string.login_device_instructions, code.verificationUrl), style = YType.Body)
    SelectionContainer { Text(code.userCode, style = YType.AlbumTitle) }
    TextButton(onClick = { openDevicePage(context, code) }) {
        Text(stringResource(R.string.login_device_open), style = YType.Button, color = YColors.Ink)
    }
    Text(stringResource(R.string.login_device_waiting), style = YType.Meta)
    TextButton(onClick = onCancel) {
        Text(stringResource(R.string.login_device_cancel), style = YType.Button, color = YColors.Ink)
    }
}

private fun openDevicePage(context: Context, code: DeviceCode) {
    val browser = Intent(Intent.ACTION_VIEW, Uri.parse(code.verificationUrl))
    try {
        context.startActivity(browser)
    } catch (_: ActivityNotFoundException) {
        Toast.makeText(context, R.string.login_device_no_browser, Toast.LENGTH_LONG).show()
    }
}
