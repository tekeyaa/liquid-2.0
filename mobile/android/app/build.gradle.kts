plugins {
    id("com.android.application")
}

android {
    namespace = "org.luminary.browser"
    compileSdk = 36

    defaultConfig {
        applicationId = "org.luminary.browser"
        minSdk = 29
        targetSdk = 34
        versionCode = 1
        versionName = "0.1.0-alpha.1"
    }
}

dependencies {
    implementation("androidx.games:games-activity:4.4.0")
    implementation("androidx.appcompat:appcompat:1.7.1")
}
