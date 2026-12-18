//! Outfit stripping and restoration state machine.
//!
//! The controller copies the current protagonist's outfit into an outfit
//! collection, builds a stripped copy that keeps body, face, and hair kits,
//! and applies it through VISE's outfit collection hooks. A snapshot of the
//! original outfit is kept so the player can restore it with the same key.
//!
//! Only one load/apply operation may be pending at a time. Every failure path
//! releases the game collections it owns before returning.

use std::collections::HashMap;

use crate::abi::{Host, NativeHandle};
use crate::catalog;
use crate::game::{NativeResult, Natives};
use crate::hotkey::HOTKEY_NAME;
use crate::logging::{info, warn};

pub(crate) const GIVE_UP_SECONDS: f64 = 5.0;
const MAX_ITEMS: i32 = 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PendingKind {
    Strip,
    Restore,
}

#[derive(Debug)]
struct Pending {
    kind: PendingKind,
    ped: NativeHandle,
    key: u64,
    load_collection: i32,
    snapshot_collection: Option<i32>,
    request: Option<NativeHandle>,
    waited: f64,
    removed: usize,
    kept: usize,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct StripResult {
    removed: usize,
    kept: usize,
}

/// Per-session outfit state. One instance lives in the global plugin state.
pub(crate) struct OutfitController {
    snapshots: HashMap<u64, i32>,
    pending: Option<Pending>,
    armed: bool,
    last_ped: Option<NativeHandle>,
}

impl OutfitController {
    pub(crate) fn new() -> Self {
        Self {
            snapshots: HashMap::new(),
            pending: None,
            armed: false,
            last_ped: None,
        }
    }

    /// Advances the state machine by one script tick.
    ///
    /// `toggle_pressed` is true on the tick where F11 was pressed. While an
    /// outfit operation is pending, the key is consumed but ignored.
    pub(crate) fn tick(
        &mut self,
        host: Host,
        natives: Natives,
        dt: f64,
        toggle_pressed: bool,
    ) {
        let dt = if dt.is_finite() && dt > 0.0 {
            dt
        } else {
            0.0
        };

        if self.pending.is_some() {
            self.poll_pending(host, natives, dt);
            return;
        }

        let Some(ped) = current_player_ped(host, natives) else {
            return;
        };
        if !matches!(natives.does_entity_exist(host, ped), Ok(true)) {
            return;
        }
        let Ok(key) = natives.get_entity_model(host, ped) else {
            return;
        };

        let changed = self.last_ped.is_some_and(|last| last != ped);
        self.last_ped = Some(ped);

        if toggle_pressed {
            if self.snapshots.contains_key(&key) {
                self.armed = false;
                self.start_restore(host, natives, ped, key);
            } else {
                self.armed = true;
                self.start_strip(host, natives, ped, key);
            }
            return;
        }

        if changed {
            if self.armed {
                self.start_strip(host, natives, ped, key);
            } else if self.snapshots.contains_key(&key) {
                self.start_restore(host, natives, ped, key);
            }
        }
    }

    fn poll_pending(&mut self, host: Host, natives: Natives, dt: f64) {
        let Some(mut pending) = self.pending.take() else {
            return;
        };

        let current = current_player_ped(host, natives);
        let still_valid = match current {
            Some(current) if current == pending.ped => {
                matches!(natives.does_entity_exist(host, pending.ped), Ok(true))
            }
            _ => false,
        };
        if !still_valid {
            self.abort_pending(
                host,
                natives,
                pending,
                "controlled protagonist changed or no longer exists",
            );
            return;
        }

        pending.waited += dt;

        if pending.request.is_none() {
            match natives.get_appearance_of_outfit_collection(host, pending.load_collection) {
                Ok(request) if !request.is_zero() => pending.request = Some(request),
                Ok(_) => {}
                Err(error) => {
                    self.abort_pending(
                        host,
                        natives,
                        pending,
                        &format!("failed to get outfit request: {error}"),
                    );
                    return;
                }
            }
        }

        if let Some(request) = pending.request {
            match natives.has_outfit_request_loaded(host, request) {
                Ok(true) => {
                    match natives.apply_inventory_item_to_ped(host, pending.ped, request, false) {
                        Ok(applied) => {
                            if !applied {
                                warn(host, "outfit apply returned false (continuing)");
                            }
                            self.complete_pending(host, natives, pending);
                        }
                        Err(error) => self.abort_pending(
                            host,
                            natives,
                            pending,
                            &format!("apply failed: {error}"),
                        ),
                    }
                    return;
                }
                Ok(false) => {}
                Err(error) => {
                    self.abort_pending(
                        host,
                        natives,
                        pending,
                        &format!("failed to check outfit request: {error}"),
                    );
                    return;
                }
            }
        }

        if pending.waited > GIVE_UP_SECONDS {
            self.abort_pending(host, natives, pending, "outfit loading timed out");
            return;
        }

        self.pending = Some(pending);
    }

    fn complete_pending(&mut self, host: Host, natives: Natives, pending: Pending) {
        release_collection(host, natives, pending.load_collection);

        match pending.kind {
            PendingKind::Strip => {
                let old = self.snapshots.get(&pending.key).copied();
                if let Some(snapshot) = pending.snapshot_collection {
                    self.snapshots.insert(pending.key, snapshot);
                    if let Some(old) = old {
                        if old != snapshot {
                            release_collection(host, natives, old);
                        }
                    }
                }
                knock_props(host, natives, pending.ped);
                info(
                    host,
                    &format!(
                        "clothing stripped (removed {}, kept {}). Press {} to restore.",
                        pending.removed, pending.kept, HOTKEY_NAME
                    ),
                );
            }
            PendingKind::Restore => {
                if let Some(snapshot) = self.snapshots.remove(&pending.key) {
                    release_collection(host, natives, snapshot);
                }
                info(
                    host,
                    &format!(
                        "clothing restored (items: {}). Press {} to strip again.",
                        pending.kept, HOTKEY_NAME
                    ),
                );
            }
        }

        self.pending = None;
    }

    fn abort_pending(&mut self, host: Host, natives: Natives, pending: Pending, reason: &str) {
        release_collection(host, natives, pending.load_collection);
        if let Some(snapshot) = pending.snapshot_collection {
            release_collection(host, natives, snapshot);
        }
        self.pending = None;

        match pending.kind {
            PendingKind::Strip => warn(host, &format!("strip failed: {reason}")),
            PendingKind::Restore => warn(
                host,
                &format!("restore failed: {reason} (snapshot kept, you can retry)"),
            ),
        }
    }

    fn start_strip(&mut self, host: Host, natives: Natives, ped: NativeHandle, key: u64) -> bool {
        let Some((collection, result)) = build_stripped_collection(host, natives, ped) else {
            return false;
        };

        if result.removed == 0 {
            release_collection(host, natives, collection);
            info(
                host,
                &format!("nothing to strip (kept: {})", result.kept),
            );
            return false;
        }

        let Some(snapshot) = create_snapshot(host, natives, ped) else {
            release_collection(host, natives, collection);
            return false;
        };

        match natives.load_outfit_collection(host, collection) {
            Ok(true) => {}
            Ok(false) => {
                warn(host, "failed to load stripped outfit: game refused");
                release_collection(host, natives, collection);
                release_collection(host, natives, snapshot);
                return false;
            }
            Err(error) => {
                warn(
                    host,
                    &format!("failed to load stripped outfit: {error}"),
                );
                release_collection(host, natives, collection);
                release_collection(host, natives, snapshot);
                return false;
            }
        }

        self.pending = Some(Pending {
            kind: PendingKind::Strip,
            ped,
            key,
            load_collection: collection,
            snapshot_collection: Some(snapshot),
            request: None,
            waited: 0.0,
            removed: result.removed,
            kept: result.kept,
        });
        info(
            host,
            &format!(
                "loading stripped outfit: removed {}, kept {}",
                result.removed, result.kept
            ),
        );
        true
    }

    fn start_restore(&mut self, host: Host, natives: Natives, ped: NativeHandle, key: u64) -> bool {
        let Some(&snapshot) = self.snapshots.get(&key) else {
            return false;
        };

        let items = match list_collection_items(host, natives, snapshot) {
            Ok(items) => items,
            Err(error) => {
                warn(host, &format!("failed to read saved outfit: {error}"));
                return false;
            }
        };
        if items.is_empty() {
            info(host, "saved outfit is empty, dropping snapshot");
            release_collection(host, natives, snapshot);
            self.snapshots.remove(&key);
            return false;
        }

        let collection = match request_collection(
            host,
            natives,
            "failed to create collection for restoring outfit",
        ) {
            Some(collection) => collection,
            None => return false,
        };

        let fill_result = (|| -> NativeResult<usize> {
            let mut inserted = 0usize;
            for &item in &items {
                if natives.insert_outfit_collection_item(host, collection, item)? {
                    inserted += 1;
                }
            }
            Ok(inserted)
        })();
        let inserted = match fill_result {
            Ok(inserted) => inserted,
            Err(error) => {
                warn(host, &format!("failed to fill restore collection: {error}"));
                release_collection(host, natives, collection);
                return false;
            }
        };
        if inserted == 0 {
            info(
                host,
                "game accepted none of the saved items; snapshot kept",
            );
            release_collection(host, natives, collection);
            return false;
        }

        match natives.load_outfit_collection(host, collection) {
            Ok(true) => {}
            Ok(false) => {
                warn(host, "failed to load saved outfit: game refused");
                release_collection(host, natives, collection);
                return false;
            }
            Err(error) => {
                warn(host, &format!("failed to load saved outfit: {error}"));
                release_collection(host, natives, collection);
                return false;
            }
        }

        self.pending = Some(Pending {
            kind: PendingKind::Restore,
            ped,
            key,
            load_collection: collection,
            snapshot_collection: None,
            request: None,
            waited: 0.0,
            removed: 0,
            kept: inserted,
        });
        info(host, &format!("restoring outfit: {inserted} items"));
        true
    }

    #[cfg(test)]
    pub(crate) fn snapshot_count(&self) -> usize {
        self.snapshots.len()
    }

    #[cfg(test)]
    pub(crate) fn has_pending(&self) -> bool {
        self.pending.is_some()
    }

    #[cfg(test)]
    pub(crate) fn is_armed(&self) -> bool {
        self.armed
    }
}

fn current_player_ped(host: Host, natives: Natives) -> Option<NativeHandle> {
    natives
        .player_ped_id(host)
        .ok()
        .filter(|handle| !handle.is_zero())
}

fn request_collection(host: Host, natives: Natives, failure: &str) -> Option<i32> {
    match natives.request_outfit_collection(host) {
        Ok(collection) if collection > 0 => Some(collection),
        Ok(_) => {
            warn(host, failure);
            None
        }
        Err(error) => {
            warn(host, &format!("{failure}: {error}"));
            None
        }
    }
}

fn release_collection(host: Host, natives: Natives, collection: i32) {
    if let Err(error) = natives.release_outfit_collection(host, collection) {
        warn(
            host,
            &format!("failed to release outfit collection {collection}: {error}"),
        );
    }
}

fn list_collection_items(host: Host, natives: Natives, collection: i32) -> NativeResult<Vec<u64>> {
    let mut items = Vec::new();
    for index in 0..MAX_ITEMS {
        let item = natives.get_outfit_collection_item(host, collection, index)?;
        if item == 0 {
            break;
        }
        items.push(item);
    }
    Ok(items)
}

/// Tests whether `item` carries one of `tags` using a single-item probe in the
/// persistent empty `temp` collection. The tag filter removes the item when a
/// tag matches; otherwise the item is removed explicitly to leave `temp` empty.
fn item_has_tag(
    host: Host,
    natives: Natives,
    temp: i32,
    item: u64,
    item_hash: u32,
    tags: &[u32],
) -> NativeResult<bool> {
    if !natives.insert_outfit_collection_item(host, temp, item)? {
        return Ok(false);
    }
    for &tag in tags {
        if natives.remove_outfit_collection_items_with_tag(host, temp, tag)? {
            return Ok(true);
        }
    }
    let _ = natives.remove_outfit_collection_item(host, temp, item_hash)?;
    Ok(false)
}

fn strip_items(
    host: Host,
    natives: Natives,
    collection: i32,
    temp: Option<i32>,
    items: &[u64],
) -> NativeResult<StripResult> {
    let mut result = StripResult::default();

    for &item in items {
        let hash = item as u32;

        if hash == catalog::BODY_MALE || hash == catalog::BODY_FEMALE || catalog::is_body_kit(hash)
        {
            result.kept += 1;
            continue;
        }

        if catalog::is_clothing_kit(hash) {
            if natives.remove_outfit_collection_item(host, collection, hash)? {
                result.removed += 1;
            } else {
                result.kept += 1;
                warn(host, &format!("could not remove item 0x{item:016X}"));
            }
            continue;
        }

        let mut is_body = false;
        let mut is_clothing = false;
        if let Some(temp) = temp {
            is_body = item_has_tag(host, natives, temp, item, hash, &catalog::BODY_TAGS)?;
            if !is_body {
                is_clothing = item_has_tag(
                    host,
                    natives,
                    temp,
                    item,
                    hash,
                    &catalog::CLOTHING_TAGS,
                )? || item_has_tag(
                    host,
                    natives,
                    temp,
                    item,
                    hash,
                    &catalog::CLOTHING_CATEGORY_HASHES,
                )?;
            }
        }

        if is_body {
            result.kept += 1;
        } else if is_clothing {
            if natives.remove_outfit_collection_item(host, collection, hash)? {
                result.removed += 1;
            } else {
                result.kept += 1;
                warn(host, &format!("could not remove item 0x{item:016X}"));
            }
        } else {
            result.kept += 1;
            warn(host, &format!("unknown item kept: 0x{item:016X}"));
        }
    }

    Ok(result)
}

fn strip_clothing(host: Host, natives: Natives, collection: i32) -> NativeResult<StripResult> {
    let items = list_collection_items(host, natives, collection)?;
    if items.is_empty() {
        return Ok(StripResult::default());
    }

    let temp = match natives.request_outfit_collection(host)? {
        id if id > 0 => Some(id),
        _ => None,
    };

    let outcome = strip_items(host, natives, collection, temp, &items);
    if let Some(temp) = temp {
        release_collection(host, natives, temp);
    }
    outcome
}

fn build_stripped_collection(
    host: Host,
    natives: Natives,
    ped: NativeHandle,
) -> Option<(i32, StripResult)> {
    let collection = request_collection(host, natives, "failed to create outfit collection")?;

    match natives.copy_ped_outfit_to_collection(host, ped, collection) {
        Ok(true) => {}
        Ok(false) => {
            warn(host, "failed to copy ped outfit: game refused");
            release_collection(host, natives, collection);
            return None;
        }
        Err(error) => {
            warn(host, &format!("failed to copy ped outfit: {error}"));
            release_collection(host, natives, collection);
            return None;
        }
    }

    match strip_clothing(host, natives, collection) {
        Ok(result) => Some((collection, result)),
        Err(error) => {
            warn(host, &format!("failed to analyze outfit: {error}"));
            release_collection(host, natives, collection);
            None
        }
    }
}

fn create_snapshot(host: Host, natives: Natives, ped: NativeHandle) -> Option<i32> {
    let snapshot = request_collection(host, natives, "failed to create snapshot collection")?;

    match natives.copy_ped_outfit_to_collection(host, ped, snapshot) {
        Ok(true) => Some(snapshot),
        Ok(false) => {
            warn(host, "failed to save outfit snapshot: game refused");
            release_collection(host, natives, snapshot);
            None
        }
        Err(error) => {
            warn(host, &format!("failed to save outfit snapshot: {error}"));
            release_collection(host, natives, snapshot);
            None
        }
    }
}

fn knock_props(host: Host, natives: Natives, ped: NativeHandle) {
    // KNOCK_OFF_PED_PROP: the first flag is not read by the game's stub; the
    // remaining flags are hat, glasses, and helmet.
    if let Err(error) = natives.knock_off_ped_prop(host, ped, false, true, true, true) {
        warn(
            host,
            &format!("failed to knock off headwear/glasses: {error}"),
        );
    }
}
