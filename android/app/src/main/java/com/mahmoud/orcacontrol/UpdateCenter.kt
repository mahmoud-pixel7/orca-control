package com.mahmoud.orcacontrol

import android.content.Context
import android.content.Intent
import android.net.Uri

/**
 * The update button. The owner's update center on this phone installs the new version from the home computer
 * and opens this app again. This app itself never looks for updates.
 */
object UpdateCenter {
    private fun request(context: Context): Intent =
        Intent("com.mahmoud.appcenter.UPDATE", Uri.parse("package:${context.packageName}"))
            .setPackage("com.mahmoud.appcenter")
            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)

    /** Without the center on this phone there is nothing to press, so the button is hidden. */
    fun isHere(context: Context): Boolean = request(context).resolveActivity(context.packageManager) != null

    fun open(context: Context) {
        runCatching { context.startActivity(request(context)) }
    }
}
