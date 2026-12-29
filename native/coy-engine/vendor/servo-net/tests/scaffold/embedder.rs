/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

// Coy: this file is not in the release. No page of these tests needs Servo's resources.

use std::path::PathBuf;

use embedder_traits::EventLoopWaker;
use embedder_traits::resources::{Resource, ResourceBytes, ResourceReaderMethods};

/// Servo's lists and pages, which no load here needs. Empty is allowed.
struct NoResources;

embedder_traits::submit_resource_reader!(&NoResources);

impl ResourceReaderMethods for NoResources {
    fn read(&self, _: Resource) -> ResourceBytes {
        ResourceBytes::from_static(b"")
    }
    fn sandbox_access_files(&self) -> Vec<PathBuf> {
        Vec::new()
    }
    fn sandbox_access_files_dirs(&self) -> Vec<PathBuf> {
        Vec::new()
    }
}

pub struct Waker;

impl EventLoopWaker for Waker {
    fn wake(&self) {}
    fn clone_box(&self) -> Box<dyn EventLoopWaker> {
        Box::new(Self)
    }
}
