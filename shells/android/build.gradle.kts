// Gradle comes from the Nix devshell (`nix develop .#android`), which also
// sets ANDROID_HOME and the aapt2 override. There is deliberately no gradlew.
plugins {
    alias(libs.plugins.android.application) apply false
    alias(libs.plugins.android.library) apply false
    alias(libs.plugins.kotlin.compose) apply false
    alias(libs.plugins.roborazzi) apply false
}
