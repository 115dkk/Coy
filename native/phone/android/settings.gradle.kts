pluginManagement {
    repositories {
        google()
        // Google's mirror of Maven Central, first: Central refuses the runners of CI for minutes when many ask at once (429), and Gradle
        // then does not go on to the next repository. What the mirror does not have yet comes from Central.
        maven("https://maven-central.storage-download.googleapis.com/maven2/")
        mavenCentral()
        gradlePluginPortal()
    }
}

dependencyResolutionManagement {
    repositoriesMode = RepositoriesMode.FAIL_ON_PROJECT_REPOS
    repositories {
        google()
        maven("https://maven-central.storage-download.googleapis.com/maven2/")
        mavenCentral()
    }
}

rootProject.name = "coy-android"
include(":app", ":operator")
