//! Resolved GTA VI 1.0.2.1 native hashes and typed native call wrappers.
//!
//! The plugin resolves native names through VISE instead of hardcoding call
//! hashes. Every wrapper returns a `Result` so the outfit state machine can
//! release its collections on every error path.

use core::fmt;

use crate::abi::{Host, NativeCall, NativeHandle, ViseStatus, VISE_OK};

pub type NativeResult<T> = Result<T, NativeError>;

/// Error returned when resolving or invoking a native fails.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NativeError {
    native: &'static str,
    status: ViseStatus,
}

impl NativeError {
    fn new(native: &'static str, status: ViseStatus) -> Self {
        Self { native, status }
    }

    #[cfg(test)]
    pub(crate) fn native(self) -> &'static str {
        self.native
    }
}

impl fmt::Display for NativeError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "{} returned {} ({})",
            self.native,
            crate::abi::status_name(self.status),
            self.status
        )
    }
}

impl std::error::Error for NativeError {}

fn invoke(
    host: Host,
    native: &'static str,
    hash: u64,
    call: &mut NativeCall,
) -> NativeResult<()> {
    let status = host.invoke_native(hash, call.ctx_mut());
    if status == VISE_OK {
        Ok(())
    } else {
        Err(NativeError::new(native, status))
    }
}

fn resolve_one(host: Host, native: &'static str) -> NativeResult<u64> {
    host.resolve_native_name(native)
        .map_err(|status| NativeError::new(native, status))
}

/// Callable hashes for every native used by the outfit controller.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Natives {
    player_ped_id: u64,
    does_entity_exist: u64,
    get_entity_model: u64,
    release_outfit_collection: u64,
    request_outfit_collection: u64,
    copy_ped_outfit_to_collection: u64,
    insert_outfit_collection_item: u64,
    remove_outfit_collection_item: u64,
    remove_outfit_collection_items_with_tag: u64,
    get_appearance_of_outfit_collection: u64,
    has_outfit_request_loaded: u64,
    apply_inventory_item_to_ped: u64,
    load_outfit_collection: u64,
    get_outfit_collection_item: u64,
    knock_off_ped_prop: u64,
}

impl Natives {
    pub(crate) fn resolve(host: Host) -> NativeResult<Self> {
        Ok(Self {
            player_ped_id: resolve_one(host, "PLAYER::PLAYER_PED_ID")?,
            does_entity_exist: resolve_one(host, "ENTITY::DOES_ENTITY_EXIST")?,
            get_entity_model: resolve_one(host, "ENTITY::GET_ENTITY_MODEL")?,
            release_outfit_collection: resolve_one(host, "MISC::_RELEASE_OUTFIT_COLLECTION")?,
            request_outfit_collection: resolve_one(host, "MISC::_REQUEST_OUTFIT_COLLECTION")?,
            copy_ped_outfit_to_collection: resolve_one(
                host,
                "MISC::_COPY_PED_OUTFIT_TO_COLLECTION",
            )?,
            insert_outfit_collection_item: resolve_one(
                host,
                "MISC::_INSERT_OUTFIT_COLLECTION_ITEM",
            )?,
            remove_outfit_collection_item: resolve_one(
                host,
                "MISC::_REMOVE_OUTFIT_COLLECTION_ITEM",
            )?,
            remove_outfit_collection_items_with_tag: resolve_one(
                host,
                "MISC::_REMOVE_OUTFIT_COLLECTION_ITEMS_WITH_TAG",
            )?,
            get_appearance_of_outfit_collection: resolve_one(
                host,
                "MISC::_GET_APPEARANCE_OF_OUTFIT_COLLECTION",
            )?,
            has_outfit_request_loaded: resolve_one(
                host,
                "MISC::_HAS_OUTFIT_REQUEST_LOADED",
            )?,
            apply_inventory_item_to_ped: resolve_one(
                host,
                "INVENTORY::_APPLY_INVENTORY_ITEM_TO_PED",
            )?,
            // Registered dynamically by VISE's outfit collection hooks.
            load_outfit_collection: resolve_one(host, "VISE::_LOAD_OUTFIT_COLLECTION")?,
            get_outfit_collection_item: resolve_one(host, "VISE::_GET_OUTFIT_COLLECTION_ITEM")?,
            knock_off_ped_prop: resolve_one(host, "PED::KNOCK_OFF_PED_PROP")?,
        })
    }

    pub(crate) fn player_ped_id(self, host: Host) -> NativeResult<NativeHandle> {
        let mut call = NativeCall::new();
        invoke(host, "PLAYER::PLAYER_PED_ID", self.player_ped_id, &mut call)?;
        Ok(call.return_native_handle())
    }

    pub(crate) fn does_entity_exist(
        self,
        host: Host,
        ped: NativeHandle,
    ) -> NativeResult<bool> {
        let mut call = NativeCall::new();
        call.push_native_handle(ped);
        invoke(
            host,
            "ENTITY::DOES_ENTITY_EXIST",
            self.does_entity_exist,
            &mut call,
        )?;
        Ok(call.return_bool())
    }

    pub(crate) fn get_entity_model(self, host: Host, ped: NativeHandle) -> NativeResult<u64> {
        let mut call = NativeCall::new();
        call.push_native_handle(ped);
        invoke(
            host,
            "ENTITY::GET_ENTITY_MODEL",
            self.get_entity_model,
            &mut call,
        )?;
        Ok(call.return_u64())
    }

    pub(crate) fn release_outfit_collection(
        self,
        host: Host,
        collection: i32,
    ) -> NativeResult<()> {
        let mut call = NativeCall::new();
        call.push_i32(collection);
        invoke(
            host,
            "MISC::_RELEASE_OUTFIT_COLLECTION",
            self.release_outfit_collection,
            &mut call,
        )
    }

    pub(crate) fn request_outfit_collection(self, host: Host) -> NativeResult<i32> {
        let mut call = NativeCall::new();
        invoke(
            host,
            "MISC::_REQUEST_OUTFIT_COLLECTION",
            self.request_outfit_collection,
            &mut call,
        )?;
        Ok(call.return_i32())
    }

    pub(crate) fn copy_ped_outfit_to_collection(
        self,
        host: Host,
        ped: NativeHandle,
        collection: i32,
    ) -> NativeResult<bool> {
        let mut call = NativeCall::new();
        call.push_native_handle(ped);
        call.push_i32(collection);
        invoke(
            host,
            "MISC::_COPY_PED_OUTFIT_TO_COLLECTION",
            self.copy_ped_outfit_to_collection,
            &mut call,
        )?;
        Ok(call.return_bool())
    }

    pub(crate) fn insert_outfit_collection_item(
        self,
        host: Host,
        collection: i32,
        item: u64,
    ) -> NativeResult<bool> {
        let mut call = NativeCall::new();
        call.push_i32(collection);
        call.push_u64(item);
        invoke(
            host,
            "MISC::_INSERT_OUTFIT_COLLECTION_ITEM",
            self.insert_outfit_collection_item,
            &mut call,
        )?;
        Ok(call.return_bool())
    }

    pub(crate) fn remove_outfit_collection_item(
        self,
        host: Host,
        collection: i32,
        item_hash: u32,
    ) -> NativeResult<bool> {
        let mut call = NativeCall::new();
        call.push_i32(collection);
        call.push_u32(item_hash);
        invoke(
            host,
            "MISC::_REMOVE_OUTFIT_COLLECTION_ITEM",
            self.remove_outfit_collection_item,
            &mut call,
        )?;
        Ok(call.return_bool())
    }

    pub(crate) fn remove_outfit_collection_items_with_tag(
        self,
        host: Host,
        collection: i32,
        tag: u32,
    ) -> NativeResult<bool> {
        let mut call = NativeCall::new();
        call.push_i32(collection);
        call.push_u32(tag);
        invoke(
            host,
            "MISC::_REMOVE_OUTFIT_COLLECTION_ITEMS_WITH_TAG",
            self.remove_outfit_collection_items_with_tag,
            &mut call,
        )?;
        Ok(call.return_bool())
    }

    pub(crate) fn get_appearance_of_outfit_collection(
        self,
        host: Host,
        collection: i32,
    ) -> NativeResult<NativeHandle> {
        let mut call = NativeCall::new();
        call.push_i32(collection);
        invoke(
            host,
            "MISC::_GET_APPEARANCE_OF_OUTFIT_COLLECTION",
            self.get_appearance_of_outfit_collection,
            &mut call,
        )?;
        Ok(call.return_native_handle())
    }

    pub(crate) fn has_outfit_request_loaded(
        self,
        host: Host,
        request: NativeHandle,
    ) -> NativeResult<bool> {
        let mut call = NativeCall::new();
        call.push_native_handle(request);
        invoke(
            host,
            "MISC::_HAS_OUTFIT_REQUEST_LOADED",
            self.has_outfit_request_loaded,
            &mut call,
        )?;
        Ok(call.return_bool())
    }

    pub(crate) fn apply_inventory_item_to_ped(
        self,
        host: Host,
        ped: NativeHandle,
        request: NativeHandle,
        extra: bool,
    ) -> NativeResult<bool> {
        let mut call = NativeCall::new();
        call.push_native_handle(ped);
        call.push_native_handle(request);
        call.push_bool(extra);
        invoke(
            host,
            "INVENTORY::_APPLY_INVENTORY_ITEM_TO_PED",
            self.apply_inventory_item_to_ped,
            &mut call,
        )?;
        Ok(call.return_bool())
    }

    pub(crate) fn load_outfit_collection(
        self,
        host: Host,
        collection: i32,
    ) -> NativeResult<bool> {
        let mut call = NativeCall::new();
        call.push_i32(collection);
        invoke(
            host,
            "VISE::_LOAD_OUTFIT_COLLECTION",
            self.load_outfit_collection,
            &mut call,
        )?;
        Ok(call.return_bool())
    }

    pub(crate) fn get_outfit_collection_item(
        self,
        host: Host,
        collection: i32,
        index: i32,
    ) -> NativeResult<u64> {
        let mut call = NativeCall::new();
        call.push_i32(collection);
        call.push_i32(index);
        invoke(
            host,
            "VISE::_GET_OUTFIT_COLLECTION_ITEM",
            self.get_outfit_collection_item,
            &mut call,
        )?;
        Ok(call.return_u64())
    }

    pub(crate) fn knock_off_ped_prop(
        self,
        host: Host,
        ped: NativeHandle,
        skipped: bool,
        hat: bool,
        glasses: bool,
        helmet: bool,
    ) -> NativeResult<()> {
        let mut call = NativeCall::new();
        call.push_native_handle(ped);
        call.push_bool(skipped);
        call.push_bool(hat);
        call.push_bool(glasses);
        call.push_bool(helmet);
        invoke(
            host,
            "PED::KNOCK_OFF_PED_PROP",
            self.knock_off_ped_prop,
            &mut call,
        )
    }
}
