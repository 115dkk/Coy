# What the Android app carries

What goes into the APK besides Coy's own code (Apache-2.0, `LICENSE` at the root of the repository). Versions are those of
`gradle/libs.versions.toml` and of what these bring along (`./gradlew :app:dependencies --configuration releaseRuntimeClasspath`).

| Part                                                                                                                                  | Version                                            | Licence                                                                                                        |
| ------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------- | -------------------------------------------------------------------------------------------------------------- |
| Jetpack Compose: `androidx.compose.{animation,foundation,material,runtime,ui}`, `androidx.compose.material3`                          | 1.13.1, material3 1.5.0 (BOM 2026.12.00)           | Apache-2.0, The Android Open Source Project                                                                    |
| AndroidX: activity, core, lifecycle, navigation3, navigationevent, savedstate, window and the small libraries that they need          | 1.13.1, 1.19.0, 2.11.1, 1.2.2, 1.1.1, 1.5.0, 1.5.0 | Apache-2.0, The Android Open Source Project                                                                    |
| Kotlin: `kotlin-stdlib`, `kotlinx-coroutines`, `kotlinx-serialization-core`, `org.jetbrains:annotations`                              | 2.5.0, 1.11.0, 1.7.3, 23.0.0                       | Apache-2.0, JetBrains                                                                                          |
| JNA, `net.java.dev.jna:jna`, with its library `libjnidispatch.so`                                                                     | 5.19.1                                             | Apache-2.0 (offered besides LGPL-2.1-or-later), Timothy Wall and others                                        |
| CameraX: `androidx.camera` with its viewfinder, and `androidx.concurrent`, `androidx.exifinterface`, `androidx.tracing`               | 1.7.0, 1.1.0, 1.4.2                                | Apache-2.0, The Android Open Source Project                                                                    |
| `androidx.webkit`, with the interfaces of Chromium that it uses (`org.chromium.support_lib_boundary`)                                 | 1.18.0                                             | Apache-2.0, The Android Open Source Project; BSD-3-Clause, Copyright 2018 The Chromium Authors                 |
| What CameraX is built with: Guava, Dagger, `javax.inject`, `jakarta.inject`, AutoValue, the annotations of Error Prone and of JSR 305 | as CameraX names them                              | Apache-2.0, Google and the authors of each                                                                     |
| `org.checkerframework:checker-qual`, brought along by Guava                                                                           | as Guava names it                                  | MIT, Copyright 2004-present by the Checker Framework developers                                                |
| ZXing, `com.google.zxing:core`                                                                                                        | 3.6.0                                              | Apache-2.0, the ZXing authors                                                                                  |
| commonmark-java: `org.commonmark:commonmark` and its extensions for autolinks, strikethrough, tables and task lists                   | 0.33.0                                             | BSD-2-Clause, Copyright (c) 2015, Robin Stocker                                                                |
| autolink-java, `org.nibor.autolink:autolink`                                                                                          | 0.12.0                                             | MIT, Copyright (c) 2015 Robin Stocker                                                                          |
| `org.jspecify:jspecify`                                                                                                               | 1.0.0                                              | Apache-2.0                                                                                                     |
| Pretendard (Medium, SemiBold, Bold), from `native/desktop/assets/fonts`, unmodified                                                   | 1.3.9                                              | OFL-1.1, `LICENSES/desktop-fonts-OFL-1.1.txt`                                                                  |
| Coy Mono (JetBrains Mono with the Korean of Sarasa Mono K), from the same folder                                                      | 2.304, 1.0.44                                      | OFL-1.1, `LICENSES/desktop-fonts-OFL-1.1.txt`                                                                  |
| `libcoy_phone.so`: the Rust crates of `native/phone`                                                                                  | `native/phone/Cargo.lock`                          | each its own, `LICENSES/rust-crates-phone-NOTICE.txt`; UniFFI's runtime and its Kotlin are MPL-2.0, unmodified |
| Strings from the desktop's catalogs, `native/desktop/assets/i18n`                                                                     | with the repository                                | Apache-2.0, `NOTICE.md` at the root                                                                            |

The icons of the app are drawn for it (`ui/parts/Icons.kt`).

## Texts

Apache-2.0 is in `LICENSES/Apache-2.0.txt`, the MPL-2.0 in `LICENSES/MPL-2.0.txt`, the OFL-1.1 in
`LICENSES/desktop-fonts-OFL-1.1.txt`, the MIT licence in `licenses/MIT.txt` beside this file. The app shows all of them, with this file and
the notice of the Rust crates.

### commonmark-java (BSD-2-Clause)

> Copyright (c) 2015, Robin Stocker
> All rights reserved.
>
> Redistribution and use in source and binary forms, with or without modification, are permitted provided that the following
> conditions are met:
>
> - Redistributions of source code must retain the above copyright notice, this list of conditions and the following disclaimer.
> - Redistributions in binary form must reproduce the above copyright notice, this list of conditions and the following disclaimer in
>   the documentation and/or other materials provided with the distribution.
>
> THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS "AS IS" AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT
> LIMITED TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE
> COPYRIGHT HOLDER OR CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES
> (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION)
> HOWEVER CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE)
> ARISING IN ANY WAY OUT OF THE USE OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.

### The interfaces of Chromium (BSD-3-Clause)

> Copyright 2018 The Chromium Authors
>
> Redistribution and use in source and binary forms, with or without modification, are permitted provided that the following
> conditions are met:
>
> - Redistributions of source code must retain the above copyright notice, this list of conditions and the following disclaimer.
> - Redistributions in binary form must reproduce the above copyright notice, this list of conditions and the following disclaimer in
>   the documentation and/or other materials provided with the distribution.
> - Neither the name of Google LLC nor the names of its contributors may be used to endorse or promote products derived from this
>   software without specific prior written permission.
>
> THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS "AS IS" AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT
> LIMITED TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE
> COPYRIGHT OWNER OR CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES
> (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION)
> HOWEVER CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE)
> ARISING IN ANY WAY OUT OF THE USE OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
