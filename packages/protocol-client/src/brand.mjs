// Source: native/core/crates/mixdog-brand/src/lib.rs (ADR 0007).
export const ENV_PREFIX = 'COY_';
export const CLI_BINARY = 'coy';
export const DAEMON_BINARY = 'coyd';
export const ASKPASS_BINARY = 'coy-askpass';
export const DATA_FOLDER = '.coy';
export const PROJECT_FOLDER = '.coy';
export const RUNTIME_FOLDER = 'coy';
export const KEYCHAIN_SERVICE = 'coy';
export const discoveryFolderName = (uid) => `${RUNTIME_FOLDER}-${uid}`;
