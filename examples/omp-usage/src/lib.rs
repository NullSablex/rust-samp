//! A small open.mp component written only against `samp::omp`, the way a
//! plugin author would: no Pawn natives, handlers registered in
//! `on_omp_ready`, the Pawn VM reached through `IPawnComponent`.
//!
//! - Counts the packets and RPCs every client sends (`NetworkInEventHandler`)
//!   and publishes the totals as the `rust-samp` query rule.
//! - Greets each player and answers `/where`, `/net` and `/scripts`.
//! - On every AMX load, finds the matching `IPawnScript` and calls the
//!   `GetMaxPlayers` native through `CallNativeArray`.

use std::sync::atomic::{AtomicPtr, AtomicU32, Ordering};

use log::info;
use samp::omp::{self, IPlayer, StringView, types::Colour};
use samp::prelude::*;
use samp::{initialize_plugin, omp_handler_fn};

static PACKETS: AtomicU32 = AtomicU32::new(0);
static RPCS: AtomicU32 = AtomicU32::new(0);
static QUERY: AtomicPtr<omp::INetworkQueryExtension> = AtomicPtr::new(std::ptr::null_mut());

#[derive(Default)]
struct OmpUsage;

impl SampPlugin for OmpUsage {
    fn on_omp_ready(&mut self) {
        let Some(core) = samp::plugin::omp_core() else {
            return;
        };
        unsafe {
            register_player_handlers(core);
            register_network(core);
        }
    }

    fn on_amx_load(&mut self, amx: &Amx) {
        let Some(raw) = amx.amx() else { return };
        let Some(pawn) = samp::plugin::omp_query::<omp::Component<omp::IPawnComponent>>() else {
            return;
        };
        let script = unsafe { omp::pawn_script_for_amx(pawn.as_ptr(), raw.as_ptr()) };
        if script.is_null() {
            info!("[usage] AMX without an IPawnScript");
            return;
        }
        let id = unsafe { omp::script_get_id(script) };
        let loaded = unsafe { omp::script_is_loaded(script) };
        let max = unsafe {
            omp::script_call_native_array(script, c"GetMaxPlayers".as_ptr(), omp::Span::of(&mut []))
        };
        // 0 for the first script: the server's registry fills as scripts
        // register their natives, so it may not hold `GetMaxPlayers` yet.
        info!("[usage] script id={id} loaded={loaded} GetMaxPlayers={max}");
    }
}

unsafe fn register_player_handlers(core: *mut omp::ICore) {
    static CONNECT: omp::PlayerConnectHandlerVTable = omp::PlayerConnectHandlerVTable {
        on_player_connect: on_connect,
        on_player_disconnect: on_disconnect,
        ..omp::PlayerConnectHandlerVTable::DEFAULT
    };
    static TEXT: omp::PlayerTextHandlerVTable = omp::PlayerTextHandlerVTable {
        on_player_command_text: on_command,
        ..omp::PlayerTextHandlerVTable::DEFAULT
    };

    let pool = unsafe { omp::player_pool(core) };
    if pool.is_null() {
        return;
    }
    let connect = unsafe { omp::player_connect_dispatcher(pool) };
    if !connect.is_null() {
        // The server keeps the pointer: the handler lives as long as the process.
        let h = Box::leak(Box::new(omp::PlayerConnectHandler::new(&raw const CONNECT)));
        info!("[usage] connect handler: {}", unsafe {
            omp::add_player_connect_handler(connect, h)
        });
    }
    let text = unsafe { omp::player_text_dispatcher(pool) };
    if !text.is_null() {
        let h = Box::leak(Box::new(omp::PlayerTextHandler::new(&raw const TEXT)));
        info!("[usage] text handler: {}", unsafe {
            omp::add_player_text_handler(text, h)
        });
    }
}

unsafe fn register_network(core: *mut omp::ICore) {
    static NET_IN: omp::NetworkInHandlerVTable = omp::NetworkInHandlerVTable {
        on_receive_packet: on_packet,
        on_receive_rpc: on_rpc,
    };

    let networks = unsafe { omp::flat_set_entries(omp::core_networks(core)) };
    let Some(network) = networks
        .into_iter()
        .find(|&n| unsafe { omp::network_network_type(n) } == 0)
    else {
        info!("[usage] no legacy network");
        return;
    };
    let dispatcher = unsafe { omp::network_in_event_dispatcher(network) };
    if !dispatcher.is_null() {
        let h = Box::leak(Box::new(omp::NetworkInHandler::new(&raw const NET_IN)));
        info!("[usage] network-in handler: {}", unsafe {
            omp::add_event_handler(dispatcher, h, 0)
        });
    }
    let query = unsafe { omp::extensions::network_query_extension(network) };
    QUERY.store(query, Ordering::Release);
    publish_rule();
}

/// Writes the counters into the `rust-samp` query rule.
fn publish_rule() {
    let query = QUERY.load(Ordering::Acquire);
    if query.is_null() {
        return;
    }
    let value = format!(
        "packets={} rpcs={}",
        PACKETS.load(Ordering::Acquire),
        RPCS.load(Ordering::Acquire)
    );
    let rule = StringView::of("rust-samp");
    unsafe {
        // `false` from the remove only means the rule was not there yet.
        let _ = omp::network_query_remove_rule(query, rule);
        if !omp::network_query_add_rule(query, rule, StringView::of(&value)) {
            info!("[usage] query rule refused");
        }
    }
}

fn say(player: *mut IPlayer, text: &str) {
    unsafe { omp::player_send_message(player, Colour::rgba(120, 200, 255, 255), text) };
}

omp_handler_fn! {
    fn on_connect(_this: *mut omp::PlayerConnectHandler, player: *mut IPlayer) {
        let name = unsafe { omp::player_name(player) }.unwrap_or_default();
        info!("[usage] connect: {name}");
        say(player, "rust-samp omp-usage: try /where, /net, /scripts");
        publish_rule();
    }

    fn on_disconnect(_this: *mut omp::PlayerConnectHandler, _player: *mut IPlayer, reason: i32) {
        info!(
            "[usage] disconnect reason={reason} packets={} rpcs={}",
            PACKETS.load(Ordering::Acquire),
            RPCS.load(Ordering::Acquire)
        );
        publish_rule();
    }

    fn on_command(_this: *mut omp::PlayerTextHandler, player: *mut IPlayer, text: StringView) -> bool {
        let text = unsafe { text.as_str() };
        info!("[usage] command: {text}");
        match text {
            "/where" => {
                let p = unsafe { omp::player_position(player) };
                say(player, &format!("x={:.1} y={:.1} z={:.1}", p.x, p.y, p.z));
            }
            "/net" => {
                publish_rule();
                say(
                    player,
                    &format!(
                        "packets={} rpcs={}",
                        PACKETS.load(Ordering::Acquire),
                        RPCS.load(Ordering::Acquire)
                    ),
                );
            }
            "/scripts" => {
                let Some(pawn) = samp::plugin::omp_query::<omp::Component<omp::IPawnComponent>>()
                else {
                    return false;
                };
                let pawn = pawn.as_ptr();
                let side = unsafe { omp::pawn_side_scripts(pawn) }.map_or(0, |s| s.size);
                let main = unsafe { omp::pawn_main_script(pawn) };
                // A native with an argument, through the main script.
                let mut params = [omp::NativeParam::int(unsafe { omp::player_id(player) })];
                let connected = unsafe {
                    omp::script_call_native_array(
                        main,
                        c"IsPlayerConnected".as_ptr(),
                        omp::Span::of(&mut params),
                    )
                };
                say(player, &format!("side scripts: {side}, IsPlayerConnected(you)={connected}"));
            }
            _ => return false,
        }
        true
    }

    fn on_packet(_this: *mut omp::NetworkInHandler, _p: *mut IPlayer, _id: i32, _bs: *mut std::ffi::c_void) -> bool {
        PACKETS.fetch_add(1, Ordering::AcqRel);
        true
    }

    fn on_rpc(_this: *mut omp::NetworkInHandler, _p: *mut IPlayer, _id: i32, _bs: *mut std::ffi::c_void) -> bool {
        RPCS.fetch_add(1, Ordering::AcqRel);
        true
    }
}

initialize_plugin!(type: OmpUsage, natives: []);
