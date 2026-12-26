//! World entities: objects and pickups.
//!
//! Both follow the shape the [`vehicles`](super::vehicles) module established —
//! query the component by UID, call `create`, and talk to the handle that comes
//! back. Position comes from the shared `IEntity` subobject, so the accessors
//! are the same ones a player or a vehicle uses.
//!
//! The `create` methods are generated from the headers, with their slots
//! proved against the official binaries by `cargo xtask check-abi
//! --generated`. The `create_*` functions here are those, re-exported under
//! their old names, or fronts that take a `&str` or an SDK type.

use super::component_api::ComponentInterface;
use super::players::{
    ENTITY_OFFSET, SLOT_ENTITY_GET_ID, SLOT_ENTITY_GET_ROTATION, SLOT_ENTITY_SET_ROTATION,
};
use super::server::ServerComponent;
use super::types::{Colour, GTAQuat, StringView, UID, Vector2, Vector3};
use super::vtable::{opaque, virtual_fns};

/// UID of the Open Multiplayer `TextDraws` component.
pub const TEXTDRAWS_COMPONENT_UID: UID = 0x9b5d_c2b1_d15c_992a;

/// UID of the Open Multiplayer `GangZones` component.
pub const GANGZONES_COMPONENT_UID: UID = 0xb335_1d11_ee8d_8056;

/// UID of the Open Multiplayer `Actors` component.
pub const ACTORS_COMPONENT_UID: UID = 0xc81c_a021_eae2_ad5c;

/// UID of the Open Multiplayer `TextLabels` component.
pub const TEXTLABELS_COMPONENT_UID: UID = 0xa0c5_7ea8_0a00_9742;

/// UID of the Open Multiplayer `Menus` component.
pub const MENUS_COMPONENT_UID: UID = 0x621e_219e_b97e_e0b2;

/// UID of the Open Multiplayer `Classes` component.
pub const CLASSES_COMPONENT_UID: UID = 0x8cfb_3183_976d_a208;

/// UID of the Open Multiplayer `Objects` component.
pub const OBJECTS_COMPONENT_UID: UID = 0x59f8_415f_72da_6160;

/// UID of the Open Multiplayer `Pickups` component.
pub const PICKUPS_COMPONENT_UID: UID = 0xcf30_4faa_363d_d971;

// The `create` wrappers whose signature the generator writes as is. Their
// slots come from the headers and `check-abi` proves them; the ones below that
// take a `&str` or an SDK type are fronts for the generated function.
pub use super::generated::actors::actors_create as create_actor;
pub use super::generated::gangzones::gangzones_create as create_gangzone;
pub use super::generated::objects::objects_create as create_object;

/// How many weapon slots a spawn class carries (`MAX_WEAPON_SLOTS`).
pub const MAX_WEAPON_SLOTS: usize = 13;

/// One weapon slot of a spawn class (`WeaponSlotData`).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WeaponSlot {
    pub id: u8,
    pub ammo: u32,
}

opaque! {
    /// Opaque handle for `ITextLabelsComponent*`.
    pub ITextLabelsComponent;
    /// Opaque handle for `ITextLabel*`.
    pub ITextLabel;
    /// Opaque handle for `IMenusComponent*`.
    pub IMenusComponent;
    /// Opaque handle for `IMenu*`.
    pub IMenu;
    /// Opaque handle for `IClassesComponent*`.
    pub IClassesComponent;
    /// Opaque handle for `IClass*`.
    pub IClass;
    /// Opaque handle for `ITextDrawsComponent*`.
    pub ITextDrawsComponent;
    /// Opaque handle for `ITextDraw*`.
    pub ITextDraw;
    /// Opaque handle for `IGangZonesComponent*`.
    pub IGangZonesComponent;
    /// Opaque handle for `IGangZone*`.
    pub IGangZone;
    /// Opaque handle for `IActorsComponent*`.
    pub IActorsComponent;
    /// Opaque handle for `IActor*`.
    pub IActor;
}

/// The rectangle a gang zone covers, as `GangZonePos` declares it.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct GangZonePos {
    pub min: Vector2,
    pub max: Vector2,
}

opaque! {
    /// Opaque handle for `IObjectsComponent*`.
    pub IObjectsComponent;
    /// Opaque handle for `IPickupsComponent*`.
    pub IPickupsComponent;
    /// Opaque handle for `IPickup*`.
    pub IPickup;
}

/// What a pickup does when a player walks into it (`PickupType` in
/// `pickups.hpp`). The values the scripts use are passed straight through, so
/// this is an `i32` rather than an enum that would have to track the server's.
pub type PickupType = i32;

/// Casts a component handle obtained by UID into the objects component.
///
/// # Safety
/// `component` must be what `queryComponent(OBJECTS_COMPONENT_UID)` returned.
#[must_use]
#[deprecated(
    since = "3.6.0",
    note = "the UID and the cast can disagree; use `omp_query::<Component<IObjectsComponent>>()` and `Component::as_ptr`"
)]
pub unsafe fn as_objects_component(component: *mut ServerComponent) -> *mut IObjectsComponent {
    component.cast::<IObjectsComponent>()
}

/// Casts a component handle obtained by UID into the pickups component.
///
/// # Safety
/// `component` must be what `queryComponent(PICKUPS_COMPONENT_UID)` returned.
#[must_use]
#[deprecated(
    since = "3.6.0",
    note = "the UID and the cast can disagree; use `omp_query::<Component<IPickupsComponent>>()` and `Component::as_ptr`"
)]
pub unsafe fn as_pickups_component(component: *mut ServerComponent) -> *mut IPickupsComponent {
    component.cast::<IPickupsComponent>()
}

/// `IPickupsComponent::create(modelId, type, pos, virtualWorld, isStatic)`.
///
/// A front for the generated
/// [`pickups_create`](super::generated::pickups::pickups_create), which takes
/// the C++ `PickupType` (`uint8_t`); `pickup_type` is truncated to it.
///
/// # Safety
/// `component` must be a live `IPickupsComponent`.
#[must_use]
pub unsafe fn create_pickup(
    component: *mut IPickupsComponent,
    model: i32,
    pickup_type: PickupType,
    position: Vector3,
    virtual_world: u32,
    is_static: bool,
) -> *mut IPickup {
    // `PickupType` is a `uint8_t` enum in the header.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let pickup_type = pickup_type as u8;
    unsafe {
        super::generated::pickups::pickups_create(
            component,
            model,
            pickup_type,
            position,
            virtual_world,
            is_static,
        )
    }
}

/// Casts a component handle obtained by UID into the text draws component.
///
/// # Safety
/// `component` must be what `queryComponent(TEXTDRAWS_COMPONENT_UID)` returned.
#[must_use]
#[deprecated(
    since = "3.6.0",
    note = "the UID and the cast can disagree; use `omp_query::<Component<ITextDrawsComponent>>()` and `Component::as_ptr`"
)]
pub unsafe fn as_textdraws_component(component: *mut ServerComponent) -> *mut ITextDrawsComponent {
    component.cast::<ITextDrawsComponent>()
}

/// Casts a component handle obtained by UID into the gang zones component.
///
/// # Safety
/// `component` must be what `queryComponent(GANGZONES_COMPONENT_UID)` returned.
#[must_use]
#[deprecated(
    since = "3.6.0",
    note = "the UID and the cast can disagree; use `omp_query::<Component<IGangZonesComponent>>()` and `Component::as_ptr`"
)]
pub unsafe fn as_gangzones_component(component: *mut ServerComponent) -> *mut IGangZonesComponent {
    component.cast::<IGangZonesComponent>()
}

/// Casts a component handle obtained by UID into the actors component.
///
/// # Safety
/// `component` must be what `queryComponent(ACTORS_COMPONENT_UID)` returned.
#[must_use]
#[deprecated(
    since = "3.6.0",
    note = "the UID and the cast can disagree; use `omp_query::<Component<IActorsComponent>>()` and `Component::as_ptr`"
)]
pub unsafe fn as_actors_component(component: *mut ServerComponent) -> *mut IActorsComponent {
    component.cast::<IActorsComponent>()
}

/// `ITextDrawsComponent::create(position, text)` — a global text draw.
///
/// The text is borrowed for the call; the server copies it.
///
/// # Safety
/// `component` must be a live `ITextDrawsComponent`.
#[must_use]
pub unsafe fn create_textdraw(
    component: *mut ITextDrawsComponent,
    position: Vector2,
    text: &str,
) -> *mut ITextDraw {
    unsafe {
        super::generated::textdraws::textdraws_create(component, position, StringView::of(text))
    }
}

/// Casts a component handle obtained by UID into the text labels component.
///
/// # Safety
/// `component` must be what `queryComponent(TEXTLABELS_COMPONENT_UID)` returned.
#[must_use]
#[deprecated(
    since = "3.6.0",
    note = "the UID and the cast can disagree; use `omp_query::<Component<ITextLabelsComponent>>()` and `Component::as_ptr`"
)]
pub unsafe fn as_textlabels_component(
    component: *mut ServerComponent,
) -> *mut ITextLabelsComponent {
    component.cast::<ITextLabelsComponent>()
}

/// Casts a component handle obtained by UID into the menus component.
///
/// # Safety
/// `component` must be what `queryComponent(MENUS_COMPONENT_UID)` returned.
#[must_use]
#[deprecated(
    since = "3.6.0",
    note = "the UID and the cast can disagree; use `omp_query::<Component<IMenusComponent>>()` and `Component::as_ptr`"
)]
pub unsafe fn as_menus_component(component: *mut ServerComponent) -> *mut IMenusComponent {
    component.cast::<IMenusComponent>()
}

/// Casts a component handle obtained by UID into the classes component.
///
/// # Safety
/// `component` must be what `queryComponent(CLASSES_COMPONENT_UID)` returned.
#[must_use]
#[deprecated(
    since = "3.6.0",
    note = "the UID and the cast can disagree; use `omp_query::<Component<IClassesComponent>>()` and `Component::as_ptr`"
)]
pub unsafe fn as_classes_component(component: *mut ServerComponent) -> *mut IClassesComponent {
    component.cast::<IClassesComponent>()
}

/// `ITextLabelsComponent::create(text, colour, pos, drawDist, vw, los)` — a
/// label everyone sees.
///
/// `line_of_sight` decides whether the label shows through walls.
///
/// # Safety
/// `component` must be a live `ITextLabelsComponent`.
#[must_use]
#[allow(clippy::too_many_arguments)]
pub unsafe fn create_textlabel(
    component: *mut ITextLabelsComponent,
    text: &str,
    colour: Colour,
    position: Vector3,
    draw_distance: f32,
    virtual_world: i32,
    line_of_sight: bool,
) -> *mut ITextLabel {
    unsafe {
        super::generated::textlabels::textlabels_create(
            component,
            StringView::of(text),
            colour,
            position,
            draw_distance,
            virtual_world,
            line_of_sight,
        )
    }
}

/// `IMenusComponent::create(title, position, columns, col1Width, col2Width)`.
///
/// # Safety
/// `component` must be a live `IMenusComponent`.
#[must_use]
pub unsafe fn create_menu(
    component: *mut IMenusComponent,
    title: &str,
    position: Vector2,
    columns: u8,
    column1_width: f32,
    column2_width: f32,
) -> *mut IMenu {
    unsafe {
        super::generated::menus::menus_create(
            component,
            StringView::of(title),
            position,
            columns,
            column1_width,
            column2_width,
        )
    }
}

/// `IClassesComponent::create(skin, team, spawn, angle, weapons)` — a spawn
/// class, what `AddPlayerClass` creates on the script side.
///
/// The weapons array is passed by reference, so it only has to outlive the
/// call.
///
/// # Safety
/// `component` must be a live `IClassesComponent`.
#[must_use]
pub unsafe fn create_class(
    component: *mut IClassesComponent,
    skin: i32,
    team: i32,
    spawn: Vector3,
    angle: f32,
    weapons: &[WeaponSlot; MAX_WEAPON_SLOTS],
) -> *mut IClass {
    // `WeaponSlot` mirrors `WeaponSlotData` field for field (asserted below),
    // so the array is the one the generated wrapper takes.
    const _: () = assert!(
        std::mem::size_of::<WeaponSlot>()
            == std::mem::size_of::<super::generated::structs::WeaponSlotData>()
    );
    let weapons = unsafe {
        &*std::ptr::from_ref(weapons)
            .cast::<[super::generated::structs::WeaponSlotData; MAX_WEAPON_SLOTS]>()
    };
    unsafe {
        super::generated::classes::classes_create(component, skin, team, spawn, angle, weapons)
    }
}

virtual_fns! {
    /// `IEntity::getID()` for any entity that carries the subobject — an object, a
    /// pickup, a vehicle or a player.
    ///
    /// # Safety
    /// `entity` must point at an `IExtensible`-derived interface that also inherits
    /// `IEntity`, which every entity in the SDK does.
    #[must_use]
    pub fn entity_id(entity: u8) -> i32 = [ENTITY_OFFSET, SLOT_ENTITY_GET_ID] or -1;

    /// `IEntity::getRotation()` for any entity, as [`entity_id`] reaches it.
    ///
    /// # Safety
    /// As for [`entity_id`].
    #[must_use]
    pub fn entity_rotation(entity: u8) -> GTAQuat = [ENTITY_OFFSET, SLOT_ENTITY_GET_ROTATION] or GTAQuat::IDENTITY;

    /// `IEntity::setRotation(GTAQuat)` for any entity, as [`entity_id`] reaches it.
    ///
    /// # Safety
    /// As for [`entity_id`].
    pub fn entity_set_rotation(entity: u8, rotation: GTAQuat) = [ENTITY_OFFSET, SLOT_ENTITY_SET_ROTATION];
}

// Each interface knows its own UID, so `omp_query::<Component<I>>()` finds it.

impl ComponentInterface for IObjectsComponent {
    const UID: UID = OBJECTS_COMPONENT_UID;
}

impl ComponentInterface for IPickupsComponent {
    const UID: UID = PICKUPS_COMPONENT_UID;
}

impl ComponentInterface for ITextDrawsComponent {
    const UID: UID = TEXTDRAWS_COMPONENT_UID;
}

impl ComponentInterface for IGangZonesComponent {
    const UID: UID = GANGZONES_COMPONENT_UID;
}

impl ComponentInterface for IActorsComponent {
    const UID: UID = ACTORS_COMPONENT_UID;
}

impl ComponentInterface for ITextLabelsComponent {
    const UID: UID = TEXTLABELS_COMPONENT_UID;
}

impl ComponentInterface for IMenusComponent {
    const UID: UID = MENUS_COMPONENT_UID;
}

impl ComponentInterface for IClassesComponent {
    const UID: UID = CLASSES_COMPONENT_UID;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uids_match_the_headers() {
        assert_eq!(OBJECTS_COMPONENT_UID, 0x59f8_415f_72da_6160);
        assert_eq!(PICKUPS_COMPONENT_UID, 0xcf30_4faa_363d_d971);
    }

    #[test]
    fn the_other_uids_match() {
        assert_eq!(TEXTDRAWS_COMPONENT_UID, 0x9b5d_c2b1_d15c_992a);
        assert_eq!(GANGZONES_COMPONENT_UID, 0xb335_1d11_ee8d_8056);
        assert_eq!(ACTORS_COMPONENT_UID, 0xc81c_a021_eae2_ad5c);
    }

    #[test]
    fn the_last_batch_of_uids_match() {
        assert_eq!(TEXTLABELS_COMPONENT_UID, 0xa0c5_7ea8_0a00_9742);
        assert_eq!(MENUS_COMPONENT_UID, 0x621e_219e_b97e_e0b2);
        assert_eq!(CLASSES_COMPONENT_UID, 0x8cfb_3183_976d_a208);

        // `WeaponSlotData` is a byte and a word, and the server reads an array
        // of them.
        assert_eq!(
            std::mem::size_of::<WeaponSlot>(),
            8,
            "padded to 4-byte alignment"
        );
        assert_eq!(MAX_WEAPON_SLOTS, 13);
    }

    #[test]
    fn null_components_create_nothing() {
        let zero = Vector3::ZERO;
        assert!(unsafe { create_object(std::ptr::null_mut(), 1337, zero, zero, 0.0) }.is_null());
        assert!(unsafe { create_pickup(std::ptr::null_mut(), 1274, 1, zero, 0, true) }.is_null());
    }
}
