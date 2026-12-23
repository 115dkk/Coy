# JNA finds the fields of a structure, the methods of a library and its own classes by their names, from C and by reflection.
-keep class com.sun.jna.** { *; }
-keepattributes RuntimeVisibleAnnotations
-keep class * extends com.sun.jna.Structure { *; }
-keep class * extends com.sun.jna.Callback { *; }
-keepclassmembers class dev.dkk115.coy.core.UniffiLib { *; }
-keep class dev.dkk115.coy.core.UniffiLib { *; }
-keep class dev.dkk115.coy.core.IntegrityCheckingUniffiLib { *; }
# JNA's part for desktops, which Android does not have.
-dontwarn java.awt.**
