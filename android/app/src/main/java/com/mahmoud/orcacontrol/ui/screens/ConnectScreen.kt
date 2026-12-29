package com.mahmoud.orcacontrol.ui.screens

import android.util.Size
import androidx.camera.core.CameraSelector
import androidx.camera.core.ImageAnalysis
import androidx.camera.core.Preview
import androidx.camera.lifecycle.ProcessCameraProvider
import androidx.camera.view.PreviewView
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Edit
import androidx.compose.material.icons.rounded.QrCodeScanner
import androidx.compose.material.icons.rounded.Security
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.OutlinedTextFieldDefaults
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextDirection
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.core.content.ContextCompat
import androidx.lifecycle.compose.LocalLifecycleOwner
import com.google.zxing.BarcodeFormat
import com.google.zxing.BinaryBitmap
import com.google.zxing.DecodeHintType
import com.google.zxing.MultiFormatReader
import com.google.zxing.PlanarYUVLuminanceSource
import com.google.zxing.common.HybridBinarizer
import com.mahmoud.orcacontrol.R
import com.mahmoud.orcacontrol.core.model.OrcaParsers
import com.mahmoud.orcacontrol.ui.components.OrcaGroup
import com.mahmoud.orcacontrol.ui.components.OrcaPage
import com.mahmoud.orcacontrol.ui.components.OrcaPrimaryButton
import com.mahmoud.orcacontrol.ui.theme.LocalOrcaColors
import com.mahmoud.orcacontrol.ui.theme.OrcaType
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicBoolean

@Composable
fun ConnectScreen(
    cameraGranted: Boolean,
    pairingBusy: Boolean,
    pairingError: String?,
    canGoBack: Boolean,
    onRequestCamera: () -> Unit,
    onClearError: () -> Unit,
    onPair: (hosts: List<String>, port: Int, code: String) -> Unit,
    onBack: (() -> Unit)? = null,
) {
    val colors = LocalOrcaColors.current
    var mode by rememberSaveable { mutableStateOf("intro") } // intro | qr | manual
    var qrInvalid by remember { mutableStateOf(false) }

    var hostInput by rememberSaveable { mutableStateOf("") }
    var portInput by rememberSaveable { mutableStateOf("38471") }
    var codeInput by rememberSaveable { mutableStateOf("") }

    val errorText = when {
        qrInvalid -> stringResource(R.string.connect_invalid_qr)
        pairingError == "INVALID_PAIR_CODE" -> stringResource(R.string.connect_err_code)
        pairingError == "TOO_MANY_ATTEMPTS" -> stringResource(R.string.connect_err_too_many)
        pairingError == "PUBLIC_IP" -> stringResource(R.string.connect_err_public_ip)
        pairingError != null -> stringResource(R.string.connect_err_unreachable)
        else -> null
    }

    if (mode == "qr") {
        OrcaPage(stringResource(R.string.connect_scan_qr), "qr_page", onBack = { mode = "intro"; qrInvalid = false }) {
            item {
                if (!cameraGranted) {
                    OrcaGroup {
                        Column(Modifier.padding(20.dp), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(14.dp)) {
                            Text(stringResource(R.string.connect_camera_needed), style = OrcaType.body, color = colors.text, textAlign = TextAlign.Center)
                            OrcaPrimaryButton(stringResource(R.string.connect_grant_camera), onClick = onRequestCamera)
                        }
                    }
                } else {
                    Column(verticalArrangement = Arrangement.spacedBy(14.dp)) {
                        QrScannerView(
                            enabled = !pairingBusy,
                            onRawValue = { raw ->
                                val parsed = OrcaParsers.parsePairingQr(raw)
                                if (parsed != null) {
                                    qrInvalid = false
                                    onClearError()
                                    onPair(parsed.hosts, parsed.port, parsed.code)
                                } else {
                                    qrInvalid = true
                                }
                            },
                        )
                        if (pairingBusy) {
                            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.Center, verticalAlignment = Alignment.CenterVertically) {
                                CircularProgressIndicator(Modifier.size(18.dp), strokeWidth = 2.dp, color = colors.ink)
                                Spacer(Modifier.width(10.dp))
                                Text(stringResource(R.string.connect_pairing), style = OrcaType.callout, color = colors.secondary)
                            }
                        }
                        if (errorText != null) {
                            Text(errorText, style = OrcaType.footnote, color = colors.danger, textAlign = TextAlign.Center, modifier = Modifier.fillMaxWidth())
                        }
                    }
                }
            }
        }
        return
    }

    if (mode == "manual") {
        OrcaPage(stringResource(R.string.connect_manual_title), "manual_pair_page", onBack = { mode = "intro"; onClearError() }) {
            item {
                OrcaGroup {
                    Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
                        val fieldColors = OutlinedTextFieldDefaults.colors(
                            focusedBorderColor = colors.live,
                            unfocusedBorderColor = colors.separator,
                            focusedTextColor = colors.text,
                            unfocusedTextColor = colors.text,
                        )
                        OutlinedTextField(
                            value = hostInput,
                            onValueChange = { hostInput = it; onClearError() },
                            label = { Text(stringResource(R.string.connect_host_label)) },
                            placeholder = { Text(stringResource(R.string.connect_host_hint)) },
                            singleLine = true,
                            textStyle = OrcaType.body.copy(textDirection = TextDirection.Ltr),
                            colors = fieldColors,
                            modifier = Modifier.fillMaxWidth(),
                        )
                        OutlinedTextField(
                            value = portInput,
                            onValueChange = { if (it.length <= 5 && it.all(Char::isDigit)) portInput = it },
                            label = { Text(stringResource(R.string.connect_port_label)) },
                            singleLine = true,
                            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
                            textStyle = OrcaType.body.copy(textDirection = TextDirection.Ltr),
                            colors = fieldColors,
                            modifier = Modifier.fillMaxWidth(),
                        )
                        OutlinedTextField(
                            value = codeInput,
                            onValueChange = { if (it.length <= 6 && it.all(Char::isDigit)) { codeInput = it; onClearError() } },
                            label = { Text(stringResource(R.string.connect_code_label)) },
                            placeholder = { Text(stringResource(R.string.connect_code_hint)) },
                            singleLine = true,
                            keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
                            textStyle = OrcaType.title.copy(textDirection = TextDirection.Ltr),
                            colors = fieldColors,
                            modifier = Modifier.fillMaxWidth(),
                        )
                        if (errorText != null) {
                            Text(errorText, style = OrcaType.footnote, color = colors.danger)
                        }
                        val canSubmit = !pairingBusy && hostInput.isNotBlank() && codeInput.length == 6
                        OrcaPrimaryButton(
                            label = if (pairingBusy) stringResource(R.string.connect_pairing) else stringResource(R.string.connect_button),
                            enabled = canSubmit,
                            onClick = {
                                val port = portInput.toIntOrNull()?.coerceIn(1024, 65535) ?: 38471
                                val hosts = hostInput.split(",", " ").map(String::trim).filter(String::isNotEmpty)
                                onPair(hosts, port, codeInput)
                            },
                        )
                    }
                }
            }
        }
        return
    }

    val contentBody: @Composable () -> Unit = {
        Column(
            Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(horizontal = 20.dp, vertical = 28.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.spacedBy(20.dp),
        ) {
            Spacer(Modifier.height(16.dp))
            Box(
                Modifier.size(84.dp).clip(RoundedCornerShape(22.dp)).background(Color(0xFF0E1013))
                    .border(1.dp, colors.separator, RoundedCornerShape(22.dp)),
                contentAlignment = Alignment.Center,
            ) {
                Image(painterResource(R.drawable.ic_orca_mark), null, Modifier.size(56.dp))
            }
            Column(horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text(stringResource(R.string.connect_title), style = OrcaType.largeTitle, color = colors.text, textAlign = TextAlign.Center)
                Text(stringResource(R.string.connect_subtitle), style = OrcaType.callout, color = colors.secondary, textAlign = TextAlign.Center)
            }
            if (errorText != null) {
                Box(
                    Modifier.fillMaxWidth().clip(RoundedCornerShape(12.dp)).background(colors.dangerBg).padding(12.dp),
                ) {
                    Text(errorText, style = OrcaType.footnote, color = colors.danger, textAlign = TextAlign.Center, modifier = Modifier.fillMaxWidth())
                }
            }
            OrcaPrimaryButton(
                label = stringResource(R.string.connect_scan_qr),
                icon = Icons.Rounded.QrCodeScanner,
                onClick = {
                    onClearError()
                    qrInvalid = false
                    mode = "qr"
                    if (!cameraGranted) onRequestCamera()
                },
            )
            OrcaPrimaryButton(
                label = stringResource(R.string.connect_manual),
                container = colors.surface,
                content = colors.text,
                icon = Icons.Rounded.Edit,
                onClick = { onClearError(); mode = "manual" },
            )
            OrcaGroup {
                Row(Modifier.padding(16.dp), verticalAlignment = Alignment.Top, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                    Icon(Icons.Rounded.Security, null, tint = colors.live, modifier = Modifier.size(22.dp))
                    Text(stringResource(R.string.connect_tailscale_tip), style = OrcaType.footnote, color = colors.secondary)
                }
            }
        }
    }

    if (canGoBack && onBack != null) {
        OrcaPage(stringResource(R.string.connect_title), "connect_page", onBack = onBack) {
            item { contentBody() }
        }
    } else {
        contentBody()
    }
}

@Composable
private fun QrScannerView(enabled: Boolean, onRawValue: (String) -> Unit) {
    val context = LocalContext.current
    val lifecycleOwner = LocalLifecycleOwner.current
    val colors = LocalOrcaColors.current
    val executor = remember { Executors.newSingleThreadExecutor() }
    val reader = remember {
        MultiFormatReader().apply {
            setHints(mapOf(DecodeHintType.POSSIBLE_FORMATS to listOf(BarcodeFormat.QR_CODE)))
        }
    }
    val handled = remember { AtomicBoolean(false) }
    val lastText = remember { mutableStateOf("") }

    DisposableEffect(Unit) {
        onDispose { executor.shutdown() }
    }

    Box(
        Modifier.fillMaxWidth().aspectRatio(1f).clip(RoundedCornerShape(20.dp))
            .background(Color.Black).border(1.5.dp, colors.live.copy(alpha = 0.7f), RoundedCornerShape(20.dp)),
        contentAlignment = Alignment.Center,
    ) {
        AndroidView(
            modifier = Modifier.fillMaxSize(),
            factory = { ctx ->
                val previewView = PreviewView(ctx)
                val future = ProcessCameraProvider.getInstance(ctx)
                future.addListener({
                    val provider = runCatching { future.get() }.getOrNull() ?: return@addListener
                    val preview = Preview.Builder().build().also { it.surfaceProvider = previewView.surfaceProvider }
                    @Suppress("DEPRECATION")
                    val analysis = ImageAnalysis.Builder()
                        .setTargetResolution(Size(960, 960))
                        .setBackpressureStrategy(ImageAnalysis.STRATEGY_KEEP_ONLY_LATEST)
                        .build()
                    analysis.setAnalyzer(executor) { proxy ->
                        try {
                            if (!enabled) return@setAnalyzer
                            val plane = proxy.planes.firstOrNull() ?: return@setAnalyzer
                            val bytes = ByteArray(plane.buffer.remaining())
                            plane.buffer.get(bytes)
                            val source = PlanarYUVLuminanceSource(
                                bytes, proxy.width, proxy.height, 0, 0, proxy.width, proxy.height, false,
                            )
                            val result = runCatching { reader.decodeWithState(BinaryBitmap(HybridBinarizer(source))) }.getOrNull()
                            reader.reset()
                            val text = result?.text?.trim().orEmpty()
                            if (text.isNotEmpty() && text != lastText.value && handled.compareAndSet(false, true)) {
                                lastText.value = text
                                ContextCompat.getMainExecutor(ctx).execute {
                                    onRawValue(text)
                                    handled.set(false)
                                }
                            }
                        } finally {
                            proxy.close()
                        }
                    }
                    runCatching {
                        provider.unbindAll()
                        provider.bindToLifecycle(lifecycleOwner, CameraSelector.DEFAULT_BACK_CAMERA, preview, analysis)
                    }
                }, ContextCompat.getMainExecutor(ctx))
                previewView
            },
        )
        Box(
            Modifier.size(210.dp).border(2.dp, Color.White.copy(alpha = 0.85f), RoundedCornerShape(18.dp)),
        )
    }
}
