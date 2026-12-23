import java.util.Properties

plugins {
    alias(libs.plugins.android.application)
    alias(libs.plugins.kotlin.compose)
    alias(libs.plugins.roborazzi)
}

// The core's view model fixtures (PLAN §6, the fixture contract): the
// screenshot tests render every one of them.
val viewModelFixtures: File = rootDir.resolve("../../fixtures/viewmodels")

// Release signing (docs/android.md "Releases", Idid's). The keystore and its
// passwords live outside the repo, in the properties file named by
// IWILLDO_RELEASE_PROPERTIES, with storeFile (relative to the properties
// file, or absolute), storePassword, keyAlias and keyPassword. There is no
// default location. Without a complete file, packaging a release fails
// (checkReleaseSigning): it never falls back to the debug key or writes an
// unsigned APK. Debug builds, release compiles and unit tests don't need it.
// `nix run .#android-release` also checks the key's certificate against the
// pinned fingerprint (nix/android.nix).
val releasePropertiesFile: File? =
    providers.environmentVariable("IWILLDO_RELEASE_PROPERTIES").orNull?.takeIf { it.isNotBlank() }?.let(::File)
val releaseSigningKeys = listOf("storeFile", "storePassword", "keyAlias", "keyPassword")
val releaseSigning: Properties? =
    releasePropertiesFile?.takeIf { it.isFile }?.let { file ->
        Properties().apply { file.inputStream().use(::load) }
    }
val releaseStoreFile: File? =
    releaseSigning?.getProperty("storeFile")?.takeIf { it.isNotBlank() }?.let { path ->
        File(path).let { if (it.isAbsolute) it else releasePropertiesFile!!.absoluteFile.parentFile.resolve(path) }
    }
val releaseSigningProblem: String? =
    when {
        releasePropertiesFile == null ->
            "IWILLDO_RELEASE_PROPERTIES is not set (docs/android.md \"Releases\")"
        releaseSigning == null ->
            "no release signing properties at $releasePropertiesFile (IWILLDO_RELEASE_PROPERTIES)"
        releaseSigningKeys.any { releaseSigning.getProperty(it).isNullOrBlank() } ->
            "$releasePropertiesFile must set " +
                releaseSigningKeys.filter { releaseSigning.getProperty(it).isNullOrBlank() }.joinToString()
        releaseStoreFile?.isFile != true -> "the release keystore $releaseStoreFile does not exist"
        else -> null
    }

android {
    namespace = "com.idanreed.iwilldo"
    // Compose 1.13 requires 37.1+; the Nix SDK carries platform android-37.2.
    compileSdk {
        version = release(37) { minorApiLevel = 2 }
    }
    // Both pinned to what the Nix SDK carries (it is read-only, so AGP
    // can't download its own defaults).
    buildToolsVersion = "37.0.0"
    ndkVersion = "28.2.13676358"

    defaultConfig {
        applicationId = "com.idanreed.iwilldo"
        minSdk = 28
        targetSdk = 37
        versionCode = 1
        versionName = "0.1.0"
        // The ABIs libiwilldo_ffi.so is built for (crates/ffi/boltffi.toml).
        // Without this a dependency's 32-bit .so's would let a 32-bit device
        // install an app that can't load the core.
        ndk {
            abiFilters += listOf("arm64-v8a", "x86_64")
        }

        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
        // AppAuth's redirect receiver: `com.idanreed.iwilldo:/oauth2redirect`
        // (PLAN §4, the core's MOBILE_REDIRECT_URI).
        manifestPlaceholders["appAuthRedirectScheme"] = "com.idanreed.iwilldo"
    }

    signingConfigs {
        create("release") {
            if (releaseSigningProblem == null && releaseSigning != null) {
                storeFile = releaseStoreFile
                storePassword = releaseSigning.getProperty("storePassword")
                keyAlias = releaseSigning.getProperty("keyAlias")
                keyPassword = releaseSigning.getProperty("keyPassword")
            }
        }
    }

    buildTypes {
        release {
            // R8 stays off: the BoltFFI JNI bindings and the generated types
            // would need keep rules first.
            isMinifyEnabled = false
            if (releaseSigningProblem == null) {
                signingConfig = signingConfigs.getByName("release")
            }
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    buildFeatures {
        compose = true
        buildConfig = true
    }

    packaging {
        resources {
            excludes += "/META-INF/{AL2.0,LGPL2.1,LICENSE*,NOTICE*}"
        }
    }

    testOptions {
        unitTests {
            // Robolectric renders Compose and Glance with the app's resources.
            isIncludeAndroidResources = true
            all { test ->
                test.systemProperty("iwilldo.fixtures", viewModelFixtures.absolutePath)
                test.inputs.dir(viewModelFixtures)
                test.maxHeapSize = "3g"
            }
        }
    }
}

// The core's types are read-only data classes, new ones on every render:
// compared by value, so what didn't change isn't composed again.
composeCompiler {
    stabilityConfigurationFiles.add(layout.projectDirectory.file("compose-stability.conf"))
}

roborazzi {
    // Goldens are committed; `nix run .#android-screenshots -- record`
    // rewrites them, a plain `testDebugUnitTest` (T2) verifies them.
    outputDir.set(file("src/test/screenshots"))
}

// Packaging a release APK or bundle needs the release key (see the top of
// this file). Only packaging depends on it, so release compiles, lint and
// unit tests still run without the keystore.
val checkReleaseSigning =
    tasks.register("checkReleaseSigning") {
        description = "Fails unless the release signing properties and keystore are present."
        val problem = releaseSigningProblem
        doLast {
            if (problem != null) throw GradleException("Release signing: $problem")
        }
    }
tasks
    .matching { it.name in setOf("packageRelease", "packageReleaseBundle", "signReleaseBundle") }
    .configureEach { dependsOn(checkReleaseSigning) }

dependencies {
    implementation(project(":shared"))

    implementation(libs.androidx.core.ktx)
    implementation(libs.androidx.activity.compose)
    implementation(libs.androidx.lifecycle.process)
    implementation(libs.androidx.lifecycle.runtime.compose)
    implementation(platform(libs.androidx.compose.bom))
    implementation(libs.androidx.compose.ui)
    implementation(libs.androidx.compose.foundation)
    implementation(libs.androidx.compose.material3)
    implementation(libs.androidx.compose.ui.tooling.preview)
    implementation(libs.androidx.glance.appwidget)
    implementation(libs.androidx.work.runtime)
    implementation(libs.appauth)
    implementation(libs.okhttp)
    debugImplementation(libs.androidx.compose.ui.tooling)
    debugImplementation(libs.androidx.compose.ui.test.manifest)

    testImplementation(libs.junit)
    testImplementation(libs.robolectric)
    testImplementation(libs.roborazzi)
    testImplementation(libs.roborazzi.compose)
    testImplementation(libs.roborazzi.junit.rule)
    testImplementation(platform(libs.androidx.compose.bom))
    testImplementation(libs.androidx.compose.ui.test.junit4)
    testImplementation(libs.androidx.test.ext.junit)
    testImplementation(libs.androidx.test.core)
    testImplementation(libs.kotlinx.serialization.json)
    testImplementation(libs.kotlin.reflect)

    androidTestImplementation(platform(libs.androidx.compose.bom))
    androidTestImplementation(libs.androidx.compose.ui.test.junit4)
    androidTestImplementation(libs.androidx.test.ext.junit)
    androidTestImplementation(libs.androidx.test.runner)
    androidTestImplementation(libs.androidx.test.core)
    androidTestImplementation(libs.androidx.test.rules)
    androidTestImplementation(libs.androidx.test.uiautomator)
    androidTestImplementation(libs.androidx.work.testing)
}
