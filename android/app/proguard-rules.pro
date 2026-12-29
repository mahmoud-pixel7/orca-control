-keepattributes *Annotation*
-dontwarn org.json.**
-keep class com.mahmoud.orcacontrol.core.reporting.DiagnosticUploadWorker { *; }
-keep class com.mahmoud.orcacontrol.service.OrcaPeriodicAlertWorker { *; }
-keepclassmembers class * {
    @android.webkit.JavascriptInterface <methods>;
}
