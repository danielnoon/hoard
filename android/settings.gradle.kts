pluginManagement {
    repositories {
        google()
        mavenCentral()
        // AboutLibraries' plugin is published to the Plugin Portal only.
        gradlePluginPortal {
            content { includeGroupByRegex("com\\.mikepenz.*") }
        }
    }
}

dependencyResolutionManagement {
    repositoriesMode.set(RepositoriesMode.FAIL_ON_PROJECT_REPOS)
    repositories {
        google()
        mavenCentral()
    }
}

rootProject.name = "hoard"
include(":app")
