//! A terminal without its window. The program and its pty live in the core; this crate takes the bytes that come from there and keeps the
//! grid, and it turns keys and the mouse into the bytes that go back.
