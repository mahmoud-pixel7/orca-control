import java.util.Properties

plugins {
    alias(libs.plugins.android.application)
    alias(libs.plugins.kotlin.android)
    alias(libs.plugins.kotlin.compose)
}

val releaseSigningPropertiesFile = file(
    providers.gradleProperty("orcaSigningProperties").orNull
        ?: "${System.getProperty("user.home")}/.orca-control-signing/orca-control-release.properties",
)
val releaseSigningProperties = Properties().apply {
    if (releaseSigningPropertiesFile.exists()) {
        releaseSigningPropertiesFile.inputStream().use(::load)
    }
}

val diagnosticsProviderProperties = Properties().apply {
    rootProject.file("config/diagnostics-providers.properties").takeIf { it.isFile }?.inputStream()?.use(::load)
}
val diagnosticsGitHubClientId = providers.gradleProperty("diagnosticsGitHubClientId")
    .orElse(providers.environmentVariable("ORCA_GITHUB_CLIENT_ID"))
    .getOrElse(diagnosticsProviderProperties.getProperty("githubClientId", "").trim())
require(diagnosticsGitHubClientId.matches(Regex("[A-Za-z0-9_.-]{0,120}")))

android {
    namespace = "com.mahmoud.orcacontrol"
    compileSdk = 35

    defaultConfig {
        applicationId = "com.mahmoud.orcacontrol"
        minSdk = 26
        targetSdk = 35
        versionCode = 119
        versionName = "1.1.9"
        buildConfigField("String", "DIAGNOSTICS_GITHUB_CLIENT_ID", "\"$diagnosticsGitHubClientId\"")
        resourceConfigurations += listOf("en", "ar")
        vectorDrawables.useSupportLibrary = true
    }

    signingConfigs {
        if (releaseSigningPropertiesFile.exists()) {
            create("release") {
                storeFile = file(releaseSigningProperties.getProperty("storeFile"))
                storePassword = releaseSigningProperties.getProperty("storePassword")
                keyAlias = releaseSigningProperties.getProperty("keyAlias")
                keyPassword = releaseSigningProperties.getProperty("keyPassword")
            }
        }
    }

    buildTypes {
        release {
            isMinifyEnabled = true
            isShrinkResources = true
            signingConfig = signingConfigs.findByName("release") ?: signingConfigs.getByName("debug")
            proguardFiles(
                getDefaultProguardFile("proguard-android-optimize.txt"),
                "proguard-rules.pro",
            )
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    kotlinOptions.jvmTarget = "17"

    buildFeatures {
        compose = true
        buildConfig = true
    }

    packaging.resources.excludes += "/META-INF/{AL2.0,LGPL2.1}"

    testOptions {
        unitTests.isReturnDefaultValues = true
    }

    bundle {
        language.enableSplit = false
    }
}

dependencies {
    implementation(libs.androidx.core.ktx)
    implementation(libs.androidx.appcompat)
    implementation(libs.androidx.activity.compose)
    implementation(libs.androidx.lifecycle.runtime.compose)
    implementation(libs.androidx.lifecycle.viewmodel.compose)
    implementation(libs.androidx.datastore.preferences)
    implementation(libs.androidx.work.runtime)
    implementation(libs.androidx.camera.camera2)
    implementation(libs.androidx.camera.lifecycle)
    implementation(libs.androidx.camera.view)
    implementation(libs.zxing.core)

    implementation(platform(libs.androidx.compose.bom))
    implementation(libs.androidx.compose.ui)
    implementation(libs.androidx.compose.foundation)
    implementation(libs.androidx.compose.material3)
    implementation(libs.androidx.compose.material.icons)
    debugImplementation(libs.androidx.compose.ui.tooling)

    testImplementation(libs.junit)
    testImplementation("org.json:json:20240303")
}
