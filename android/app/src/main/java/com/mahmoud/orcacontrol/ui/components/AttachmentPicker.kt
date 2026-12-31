package com.mahmoud.orcacontrol.ui.components

import android.Manifest
import android.content.Context
import android.content.pm.PackageManager
import android.net.Uri
import android.provider.OpenableColumns
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.AttachFile
import androidx.compose.material.icons.rounded.CameraAlt
import androidx.compose.material.icons.rounded.Close
import androidx.compose.material.icons.rounded.Description
import androidx.compose.material.icons.rounded.Image
import androidx.compose.material.icons.rounded.PhotoLibrary
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.style.TextDirection
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.core.content.ContextCompat
import androidx.core.content.FileProvider
import com.mahmoud.orcacontrol.R
import com.mahmoud.orcacontrol.core.model.UploadedAttachment
import com.mahmoud.orcacontrol.ui.theme.LocalOrcaColors
import com.mahmoud.orcacontrol.ui.theme.OrcaType
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.io.ByteArrayOutputStream
import java.io.File

private const val MAX_ATTACHMENT_BYTES = 15 * 1024 * 1024

data class AttachmentPickerBinding(
    val uploading: Boolean,
    val pickGallery: () -> Unit,
    val pickCamera: () -> Unit,
    val pickFile: () -> Unit,
)

@Composable
fun rememberAttachmentPicker(
    onUpload: suspend (name: String, bytes: ByteArray) -> Result<UploadedAttachment>,
    onAdded: (UploadedAttachment) -> Unit,
    onToast: (String) -> Unit,
    onPermissionChanged: () -> Unit,
): AttachmentPickerBinding {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var uploading by remember { mutableStateOf(false) }
    var pendingCameraFile by remember { mutableStateOf<File?>(null) }

    val tooLargeMsg = stringResource(R.string.attach_too_large)
    val failedMsg = stringResource(R.string.attach_failed)
    val cameraNeededMsg = stringResource(R.string.connect_camera_needed)

    fun uploadUri(uri: Uri, fallbackName: String) {
        scope.launch {
            uploading = true
            try {
                val pair = withContext(Dispatchers.IO) { readBoundedUri(context, uri, fallbackName) }
                if (pair == null) {
                    onToast(failedMsg)
                    return@launch
                }
                val (name, bytes) = pair
                if (bytes == null) {
                    onToast(tooLargeMsg)
                    return@launch
                }
                if (bytes.isEmpty()) {
                    onToast(failedMsg)
                    return@launch
                }
                onUpload(name, bytes)
                    .onSuccess { att ->
                        if (att.path.isNotBlank()) onAdded(att) else onToast(failedMsg)
                    }
                    .onFailure { onToast(failedMsg) }
            } finally {
                uploading = false
            }
        }
    }

    val galleryLauncher = rememberLauncherForActivityResult(ActivityResultContracts.GetContent()) { uri ->
        if (uri != null) uploadUri(uri, "photo_${System.currentTimeMillis()}.jpg")
    }

    val fileLauncher = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        if (uri != null) uploadUri(uri, "file_${System.currentTimeMillis()}.bin")
    }

    val cameraLauncher = rememberLauncherForActivityResult(ActivityResultContracts.TakePicture()) { ok ->
        val file = pendingCameraFile
        pendingCameraFile = null
        if (!ok || file == null || !file.isFile) {
            file?.delete()
            return@rememberLauncherForActivityResult
        }
        scope.launch {
            uploading = true
            try {
                val bytes = withContext(Dispatchers.IO) {
                    runCatching {
                        if (file.length() > MAX_ATTACHMENT_BYTES) null else file.readBytes()
                    }.getOrNull().also { file.delete() }
                }
                if (bytes == null) {
                    onToast(tooLargeMsg)
                    return@launch
                }
                if (bytes.isEmpty()) {
                    onToast(failedMsg)
                    return@launch
                }
                val name = "photo_${System.currentTimeMillis()}.jpg"
                onUpload(name, bytes)
                    .onSuccess { att ->
                        if (att.path.isNotBlank()) onAdded(att) else onToast(failedMsg)
                    }
                    .onFailure { onToast(failedMsg) }
            } finally {
                uploading = false
            }
        }
    }

    fun launchCameraNow() {
        val dir = File(context.cacheDir, "camera").apply { mkdirs() }
        val photoFile = File(dir, "capture_${System.currentTimeMillis()}.jpg")
        val uri = runCatching {
            FileProvider.getUriForFile(context, "${context.packageName}.fileprovider", photoFile)
        }.getOrNull()
        if (uri == null) {
            onToast(failedMsg)
            return
        }
        pendingCameraFile = photoFile
        cameraLauncher.launch(uri)
    }

    val cameraPermLauncher = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
        onPermissionChanged()
        if (granted) launchCameraNow() else onToast(cameraNeededMsg)
    }

    return AttachmentPickerBinding(
        uploading = uploading,
        pickGallery = { galleryLauncher.launch("image/*") },
        pickCamera = {
            val granted = ContextCompat.checkSelfPermission(context, Manifest.permission.CAMERA) ==
                PackageManager.PERMISSION_GRANTED
            if (granted) launchCameraNow() else cameraPermLauncher.launch(Manifest.permission.CAMERA)
        },
        pickFile = { fileLauncher.launch(arrayOf("*/*")) },
    )
}

@Composable
fun AttachButtonWithMenu(
    binding: AttachmentPickerBinding,
    enabled: Boolean,
    modifier: Modifier = Modifier,
) {
    val colors = LocalOrcaColors.current
    var expanded by remember { mutableStateOf(false) }
    Box(modifier) {
        Box(
            Modifier.size(38.dp).clip(CircleShape).background(colors.raised)
                .clickable(enabled = enabled && !binding.uploading, role = Role.Button) { expanded = true },
            contentAlignment = Alignment.Center,
        ) {
            if (binding.uploading) {
                CircularProgressIndicator(Modifier.size(16.dp), strokeWidth = 2.dp, color = colors.live)
            } else {
                Icon(
                    Icons.Rounded.AttachFile,
                    stringResource(R.string.attach_file_button),
                    tint = colors.secondary,
                    modifier = Modifier.size(20.dp),
                )
            }
        }
        DropdownMenu(
            expanded = expanded,
            onDismissRequest = { expanded = false },
            containerColor = colors.surface,
        ) {
            DropdownMenuItem(
                text = { Text(stringResource(R.string.attach_gallery), color = colors.text) },
                leadingIcon = { Icon(Icons.Rounded.PhotoLibrary, null, tint = colors.live) },
                onClick = { expanded = false; binding.pickGallery() },
            )
            DropdownMenuItem(
                text = { Text(stringResource(R.string.attach_camera), color = colors.text) },
                leadingIcon = { Icon(Icons.Rounded.CameraAlt, null, tint = colors.live) },
                onClick = { expanded = false; binding.pickCamera() },
            )
            DropdownMenuItem(
                text = { Text(stringResource(R.string.attach_file), color = colors.text) },
                leadingIcon = { Icon(Icons.Rounded.Description, null, tint = colors.secondary) },
                onClick = { expanded = false; binding.pickFile() },
            )
        }
    }
}

@Composable
fun AttachmentChipsStrip(
    attachments: List<UploadedAttachment>,
    uploading: Boolean,
    onRemove: (String) -> Unit,
    modifier: Modifier = Modifier,
) {
    if (attachments.isEmpty() && !uploading) return
    val colors = LocalOrcaColors.current
    Row(
        modifier.fillMaxWidth().horizontalScroll(rememberScrollState()),
        horizontalArrangement = Arrangement.spacedBy(6.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        if (uploading) {
            Row(
                Modifier.clip(RoundedCornerShape(10.dp)).background(colors.raised)
                    .padding(horizontal = 10.dp, vertical = 6.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                CircularProgressIndicator(Modifier.size(12.dp), strokeWidth = 1.8.dp, color = colors.live)
                Text(stringResource(R.string.attach_uploading), style = OrcaType.caption, color = colors.secondary)
            }
        }
        attachments.forEach { att ->
            Row(
                Modifier.clip(RoundedCornerShape(10.dp))
                    .background(colors.raised)
                    .border(0.6.dp, colors.separator, RoundedCornerShape(10.dp))
                    .padding(start = 8.dp, end = 6.dp, top = 5.dp, bottom = 5.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(5.dp),
            ) {
                Icon(
                    if (att.isImage) Icons.Rounded.Image else Icons.Rounded.Description,
                    null,
                    tint = if (att.isImage) colors.live else colors.secondary,
                    modifier = Modifier.size(14.dp),
                )
                Text(
                    att.name,
                    style = OrcaType.caption.copy(textDirection = TextDirection.Ltr),
                    color = colors.text,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.widthIn(max = 150.dp),
                )
                Icon(
                    Icons.Rounded.Close,
                    stringResource(R.string.remove),
                    tint = colors.tertiary,
                    modifier = Modifier.size(14.dp).clickable { onRemove(att.path) },
                )
            }
        }
    }
}

private fun readBoundedUri(context: Context, uri: Uri, fallbackName: String): Pair<String, ByteArray?>? {
    val resolver = context.contentResolver
    val name = runCatching {
        resolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { c ->
            if (c.moveToFirst()) c.getString(0)?.takeIf { it.isNotBlank() } else null
        }
    }.getOrNull() ?: fallbackName

    val stream = resolver.openInputStream(uri) ?: return null
    return stream.use { input ->
        val out = ByteArrayOutputStream()
        val buf = ByteArray(16 * 1024)
        var total = 0
        while (true) {
            val n = input.read(buf)
            if (n < 0) break
            total += n
            if (total > MAX_ATTACHMENT_BYTES) {
                return@use name to null
            }
            out.write(buf, 0, n)
        }
        name to out.toByteArray()
    }
}
