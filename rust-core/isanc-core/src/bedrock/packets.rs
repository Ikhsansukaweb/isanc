use crate::bedrock::codec::{wrap_packet, Reader, Writer};
use anyhow::Result;
use uuid::Uuid;

pub const PROTOCOL_1_26_60: i32 = 2225;

pub mod id {
    pub const LOGIN: u32 = 1;
    pub const PLAY_STATUS: u32 = 2;
    pub const SERVER_TO_CLIENT_HANDSHAKE: u32 = 3;
    pub const CLIENT_TO_SERVER_HANDSHAKE: u32 = 4;
    pub const DISCONNECT: u32 = 5;
    pub const RESOURCE_PACKS_INFO: u32 = 6;
    pub const RESOURCE_PACK_STACK: u32 = 7;
    pub const RESOURCE_PACK_CLIENT_RESPONSE: u32 = 8;
    pub const TEXT: u32 = 9;
    pub const START_GAME: u32 = 11;
    pub const ADD_PLAYER: u32 = 12;
    pub const ADD_ENTITY: u32 = 13;
    pub const REMOVE_ENTITY: u32 = 14;
    pub const MOVE_ENTITY_ABSOLUTE: u32 = 18;
    pub const MOVE_PLAYER: u32 = 19;
    pub const UPDATE_BLOCK: u32 = 21;
    pub const LEVEL_EVENT: u32 = 25;
    pub const MOB_EFFECT: u32 = 28;
    pub const UPDATE_ATTRIBUTES: u32 = 29;
    pub const INVENTORY_TRANSACTION: u32 = 30;
    pub const MOB_EQUIPMENT: u32 = 31;
    pub const INTERACT: u32 = 33;
    pub const PLAYER_ACTION: u32 = 36;
    pub const SET_ENTITY_MOTION: u32 = 40;
    pub const SET_HEALTH: u32 = 42;
    pub const ANIMATE: u32 = 44;
    pub const RESPAWN: u32 = 45;
    pub const CONTAINER_OPEN: u32 = 46;
    pub const CONTAINER_CLOSE: u32 = 47;
    pub const PLAYER_HOTBAR: u32 = 48;
    pub const INVENTORY_CONTENT: u32 = 49;
    pub const INVENTORY_SLOT: u32 = 50;
    pub const BLOCK_ENTITY_DATA: u32 = 56;
    pub const LEVEL_CHUNK: u32 = 58;
    pub const CHANGE_DIMENSION: u32 = 61;
    pub const PLAYER_LIST: u32 = 63;
    pub const REQUEST_CHUNK_RADIUS: u32 = 69;
    pub const CHUNK_RADIUS_UPDATE: u32 = 70;
    pub const COMMAND_REQUEST: u32 = 77;
    pub const TRANSFER: u32 = 85;
    pub const PLAYER_SKIN: u32 = 93;
    pub const MODAL_FORM_REQUEST: u32 = 100;
    pub const MODAL_FORM_RESPONSE: u32 = 101;
    pub const REMOVE_OBJECTIVE: u32 = 106;
    pub const SET_DISPLAY_OBJECTIVE: u32 = 107;
    pub const SET_SCORE: u32 = 108;
    pub const UPDATE_BLOCK_SYNCED: u32 = 110;
    pub const MOVE_ENTITY_DELTA: u32 = 111;
    pub const SET_LOCAL_PLAYER_INITIALIZED: u32 = 113;
    pub const NETWORK_STACK_LATENCY: u32 = 115;
    pub const CLIENT_CACHE_STATUS: u32 = 129;
    pub const UPDATE_BLOCK_PROPERTIES: u32 = 134;
    pub const NETWORK_SETTINGS: u32 = 143;
    pub const PLAYER_AUTH_INPUT: u32 = 144;
    pub const ITEM_STACK_REQUEST: u32 = 147;
    pub const ITEM_STACK_RESPONSE: u32 = 148;
    pub const CORRECT_PLAYER_MOVE_PREDICTION: u32 = 161;
    pub const ITEM_REGISTRY: u32 = 162;
    pub const UPDATE_SUBCHUNK_BLOCKS: u32 = 172;
    pub const SUBCHUNK: u32 = 174;
    pub const SUBCHUNK_REQUEST: u32 = 175;
    pub const REQUEST_NETWORK_SETTINGS: u32 = 193;
    pub const OPEN_SIGN: u32 = 303;
    pub const CLIENTBOUND_CLOSE_FORM: u32 = 310;
}

pub fn encode_request_network_settings(protocol: i32) -> Vec<u8> {
    let mut w = Writer::with_capacity(8);
    w.write_i32_be(protocol);
    wrap_packet(id::REQUEST_NETWORK_SETTINGS, w.as_slice())
}

pub fn encode_login(protocol: i32, chain_json: &str, client_jwt: &str) -> Vec<u8> {
    let mut tok = Writer::with_capacity(chain_json.len() + client_jwt.len() + 16);
    tok.write_little_string(chain_json);
    tok.write_little_string(client_jwt);

    let mut w = Writer::with_capacity(tok.as_slice().len() + 16);
    w.write_i32_be(protocol);
    w.write_byte_array(tok.as_slice());
    wrap_packet(id::LOGIN, w.as_slice())
}

pub fn encode_client_to_server_handshake() -> Vec<u8> {
    wrap_packet(id::CLIENT_TO_SERVER_HANDSHAKE, &[])
}

pub fn encode_resource_pack_client_response(status: u32) -> Vec<u8> {
    let mut w = Writer::with_capacity(16);
    w.write_var_u32(status); // 2=have_all_packs, 3=completed
    w.write_string("");
    wrap_packet(id::RESOURCE_PACK_CLIENT_RESPONSE, w.as_slice())
}

pub fn encode_client_cache_status(enabled: bool) -> Vec<u8> {
    let mut w = Writer::with_capacity(2);
    w.write_bool(enabled);
    wrap_packet(id::CLIENT_CACHE_STATUS, w.as_slice())
}

pub fn encode_request_chunk_radius(radius: i32) -> Vec<u8> {
    let mut w = Writer::with_capacity(8);
    w.write_zigzag32(radius);
    w.write_u8(radius.clamp(4, 96) as u8);
    wrap_packet(id::REQUEST_CHUNK_RADIUS, w.as_slice())
}

pub fn encode_set_local_player_initialized(runtime_id: u64) -> Vec<u8> {
    let mut w = Writer::with_capacity(12);
    w.write_var_u64(runtime_id);
    wrap_packet(id::SET_LOCAL_PLAYER_INITIALIZED, w.as_slice())
}

pub fn encode_network_stack_latency(timestamp: u64, needs_response: u8) -> Vec<u8> {
    let mut w = Writer::with_capacity(12);
    w.write_u64_le(timestamp);
    w.write_u8(needs_response);
    wrap_packet(id::NETWORK_STACK_LATENCY, w.as_slice())
}

pub fn encode_text_chat(source_name: &str, message: &str, xuid: &str) -> Vec<u8> {
    let mut w = Writer::with_capacity(source_name.len() + message.len() + 32);
    w.write_bool(false); // needs_translation
    w.write_u8(1); // category = authored
    w.write_u8(1); // type = chat
    w.write_string(source_name);
    w.write_string(message);
    w.write_string(xuid);
    w.write_string(""); // platform_chat_id
    w.write_bool(false); // has_filtered_message
    wrap_packet(id::TEXT, w.as_slice())
}

pub fn encode_command_request(command: &str) -> Vec<u8> {
    let mut w = Writer::with_capacity(command.len() + 48);
    w.write_string(command);
    // CommandOrigin (1.26.60)
    w.write_string("player");
    w.write_uuid(&Uuid::new_v4());
    w.write_string("");
    w.write_i64_le(0);
    w.write_bool(false); // internal
    w.write_string("latest");
    wrap_packet(id::COMMAND_REQUEST, w.as_slice())
}

pub fn encode_player_hotbar(slot: u32) -> Vec<u8> {
    let mut w = Writer::with_capacity(8);
    w.write_var_u32(slot);
    w.write_u8(0); // inventory window
    w.write_bool(true);
    wrap_packet(id::PLAYER_HOTBAR, w.as_slice())
}

pub fn encode_container_close(window_id: i8) -> Vec<u8> {
    let mut w = Writer::with_capacity(8);
    w.write_u8(window_id as u8);
    w.write_u8(0); // container_type
    w.write_bool(false); // server_initiated
    wrap_packet(id::CONTAINER_CLOSE, w.as_slice())
}

pub fn encode_modal_form_response(form_id: u32, data_json: Option<&str>) -> Vec<u8> {
    let mut w = Writer::with_capacity(64);
    w.write_var_u32(form_id);
    if let Some(d) = data_json {
        w.write_bool(true);
        w.write_string(d);
        w.write_bool(false);
    } else {
        w.write_bool(false);
        w.write_bool(true);
        w.write_u8(0); // closed
    }
    wrap_packet(id::MODAL_FORM_RESPONSE, w.as_slice())
}

pub fn encode_subchunk_request(dimension: i32, origin: [i32; 3], offsets: &[[i8; 3]]) -> Vec<u8> {
    let mut w = Writer::with_capacity(24 + offsets.len() * 3);
    w.write_zigzag32(dimension);
    w.write_var_u32(offsets.len() as u32);
    for o in offsets {
        w.write_u8(o[0] as u8);
        w.write_u8(o[1] as u8);
        w.write_u8(o[2] as u8);
    }
    w.write_i32_le(origin[0]);
    w.write_i32_le(origin[1]);
    w.write_i32_le(origin[2]);
    wrap_packet(id::SUBCHUNK_REQUEST, w.as_slice())
}

/// 20Hz `player_auth_input` packet (1.26.60 wire format) for GrimAC/GeyserMC-clean physics, movement,
/// Sprint, block placement (`transaction`), survival breaking (`block_action`), & player-inventory `item_stack_request`.
#[allow(clippy::too_many_arguments)]
pub fn encode_player_auth_input(
    pitch: f32,
    yaw: f32,
    interact_rot: [f32; 2],
    position: [f32; 3],
    move_vec: [f32; 2],
    delta: [f32; 3],
    tick: u64,
    jumping: bool,
    sneaking: bool,
    start_sneaking: bool,
    stop_sneaking: bool,
    sprinting: bool,
    start_sprinting: bool,
    stop_sprinting: bool,
    horizontal_collision: bool,
    vertical_collision: bool,
    handled_teleport: bool,
    transaction_body: Option<&[u8]>,
    item_stack_req_body: Option<&[u8]>,
    block_actions: &[(i32, [i32; 3], i32)],
) -> Vec<u8> {
    // Sanitize rotation & movement vectors strictly so InvalidRotation / BadPackets / SimultaneousInput never fire
    let pitch = if pitch.is_finite() { pitch.clamp(-89.9, 89.9) } else { 0.0 };
    let yaw = if yaw.is_finite() {
        ((yaw + 180.0).rem_euclid(360.0)) - 180.0
    } else {
        0.0
    };
    let mut mv = [
        if move_vec[0].is_finite() { move_vec[0].clamp(-1.0, 1.0) } else { 0.0 },
        if move_vec[1].is_finite() { move_vec[1].clamp(-1.0, 1.0) } else { 0.0 },
    ];
    let mv_len = (mv[0] * mv[0] + mv[1] * mv[1]).sqrt();
    if mv_len > 1.0 {
        mv[0] /= mv_len;
        mv[1] /= mv_len;
    }
    let start_sneak = start_sneaking && !stop_sneaking;
    let stop_sneak = stop_sneaking && !start_sneaking;
    // Never sprint simultaneously with sneaking (prevents SimultaneousInput / Sprint flags!)
    let eff_sprint = sprinting && !sneaking && mv[1] > 0.1;
    let start_spr = start_sprinting && !stop_sprinting && !sneaking;
    let stop_spr = stop_sprinting && !start_sprinting;

    let mut w = Writer::with_capacity(256);
    w.write_f32_le(pitch);
    w.write_f32_le(yaw);
    w.write_vec3f(position);
    w.write_vec2f(mv);
    w.write_f32_le(yaw); // head_yaw

    // input_data bitset encoded as zigzag32 array in 1.26.60 (protocol.json InputData)
    let mut flags: Vec<i32> = Vec::with_capacity(16);
    if mv[1] > 0.1 { flags.push(10); } // up
    else if mv[1] < -0.1 { flags.push(11); } // down
    if mv[0] > 0.1 { flags.push(12); } // left (Bedrock move_vector.x > 0 is left)
    else if mv[0] < -0.1 { flags.push(13); } // right (Bedrock move_vector.x < 0 is right)
    if jumping {
        flags.push(6);  // jumping
        flags.push(31); // start_jumping
        flags.push(60); // jump_pressed_raw
        flags.push(61); // jump_current_raw
    }
    if eff_sprint {
        flags.push(7);  // sprint_down
    }
    if start_spr {
        flags.push(25); // start_sprinting (rising edge)
    }
    if stop_spr {
        flags.push(26); // stop_sprinting (falling edge)
    }
    if sneaking {
        flags.push(8);  // sneaking
        flags.push(9);  // sneak_down
        flags.push(64); // sneak_current_raw
    }
    if start_sneak {
        flags.push(27); // start_sneaking (rising edge only!)
        flags.push(63); // sneak_pressed_raw
    }
    if stop_sneak {
        flags.push(28); // stop_sneaking (falling edge — required so server exits crouch!)
        flags.push(62); // sneak_released_raw
    }
    if transaction_body.is_some() { flags.push(34); } // item_interact
    if !block_actions.is_empty() { flags.push(35); } // block_action
    if item_stack_req_body.is_some() { flags.push(36); } // item_stack_request
    if handled_teleport { flags.push(37); } // handled_teleport
    if horizontal_collision { flags.push(49); } // horizontal_collision
    if vertical_collision { flags.push(50); } // vertical_collision
    w.write_var_u32(flags.len() as u32);
    for f in flags { w.write_zigzag32(f); }

    w.write_var_u32(1); // input_mode = mouse
    w.write_var_u32(0); // play_mode = normal
    w.write_zigzag32(1); // interaction_model = crosshair (zigzag32 in 1.26.60!)
    w.write_vec2f(interact_rot); // interact_rotation
    w.write_var_u64(tick);
    w.write_vec3f(delta);
    if let Some(tx) = transaction_body {
        w.write_bool(true);
        w.write_bytes(tx);
    } else {
        w.write_bool(false); // transaction = None
    }
    if let Some(isr) = item_stack_req_body {
        w.write_bool(true);
        w.write_bytes(isr);
    } else {
        w.write_bool(false); // item_stack_request = None
    }
    if !block_actions.is_empty() {
        w.write_bool(true);
        w.write_var_u32(block_actions.len() as u32);
        for &(act, pos, face) in block_actions {
            w.write_zigzag32(act);
            w.write_zigzag32(pos[0]);
            w.write_zigzag32(pos[1]);
            w.write_zigzag32(pos[2]);
            w.write_zigzag32(face);
        }
    } else {
        w.write_bool(false); // block_action = None
    }
    w.write_bool(false); // vehicle_rotation = None
    w.write_bool(false); // predicted_vehicle = None
    w.write_vec2f(mv); // analogue_move_vector
    let yaw_rad = yaw.to_radians();
    let pitch_rad = pitch.to_radians();
    let cp = pitch_rad.cos();
    w.write_vec3f([-yaw_rad.sin() * cp, -pitch_rad.sin(), yaw_rad.cos() * cp]); // camera_orientation
    w.write_vec2f(mv); // raw_move_vector
    wrap_packet(id::PLAYER_AUTH_INPUT, w.as_slice())
}

/// Wire item descriptor for `ItemV4` client->server packets (`mob_equipment`, `inventory_transaction`, `player_auth_input`).
#[derive(Debug, Clone, Copy, Default)]
pub struct ItemV4Ref<'a> {
    pub network_id: i32,
    pub count: u16,
    pub metadata: u32,
    pub block_runtime_id: u32,
    pub extra_raw: &'a [u8],
}

/// Write Bedrock 1.26.60 `ItemV4` wire representation for client->server packets.
/// NOTE: Bedrock & GeyserMC require `has_stack_id: false` in `mob_equipment` and `inventory_transaction`!
fn write_item_v4(w: &mut Writer, item: ItemV4Ref<'_>) {
    let nid = item.network_id as i16;
    w.write_i16_le(nid);
    if nid == 0 {
        w.write_u16_le(0); // count
        w.write_var_u32(0); // metadata
        w.write_bool(false); // has_stack_id
        w.write_var_u32(0); // block_runtime_id
        w.write_byte_array(&[0u8; 10]); // extra (has_nbt=0, can_place_on=0, can_destroy=0)
        return;
    }
    w.write_u16_le(item.count.max(1));
    w.write_var_u32(item.metadata);
    w.write_bool(false); // has_stack_id MUST be false in client->server transactions/mob_equipment
    w.write_var_u32(item.block_runtime_id);
    if item.extra_raw.is_empty() {
        w.write_byte_array(&[0u8; 10]);
    } else {
        w.write_byte_array(item.extra_raw);
    }
}

/// Encode `mob_equipment` (packet 31) so server updates held item when hotbar changes.
pub fn encode_mob_equipment(
    runtime_entity_id: u64,
    slot: u8,
    item: ItemV4Ref<'_>,
) -> Vec<u8> {
    let mut w = Writer::with_capacity(48);
    w.write_var_u64(runtime_entity_id);
    write_item_v4(&mut w, item);
    w.write_u8(slot);
    w.write_u8(slot);
    w.write_u8(0); // WindowID = inventory
    wrap_packet(id::MOB_EQUIPMENT, w.as_slice())
}

/// Encode `animate` (packet 44) swing_arm (1.26.60).
pub fn encode_animate_swing(runtime_entity_id: u64) -> Vec<u8> {
    let mut w = Writer::with_capacity(24);
    w.write_u8(1); // action_id = swing_arm
    w.write_var_u64(runtime_entity_id);
    w.write_f32_le(0.0); // data
    w.write_bool(false); // has_swing_source
    w.write_u8(0); // hand = main_hand
    wrap_packet(id::ANIMATE, w.as_slice())
}

/// Encode `player_action` (packet 36, 1.26.60):
/// action: 0=start_break, 1=abort_break, 2=stop_break, 13=creative_destroy, 26=predict_break, 27=continue_break
pub fn encode_player_action(
    runtime_entity_id: u64,
    action: i32,
    pos: [i32; 3],
    face: i32,
) -> Vec<u8> {
    let mut w = Writer::with_capacity(48);
    w.write_var_u64(runtime_entity_id);
    w.write_zigzag32(action);
    // position (BlockCoordinates)
    w.write_zigzag32(pos[0]);
    w.write_zigzag32(pos[1]);
    w.write_zigzag32(pos[2]);
    // result_position (BlockCoordinates)
    w.write_zigzag32(pos[0]);
    w.write_zigzag32(pos[1]);
    w.write_zigzag32(pos[2]);
    w.write_zigzag32(face);
    wrap_packet(id::PLAYER_ACTION, w.as_slice())
}

/// Encode the `transaction` payload embedded inside `player_auth_input` (when `InputData::item_interact` = 34).
/// Exact 1.26.60 schema: `TransactionLegacy` + `TransactionActions` + `TransactionUseItem` (NO `transaction_type` field!).
pub fn encode_pai_use_item_body(
    action_type: i32,
    block_pos: [i32; 3],
    face: u8,
    hotbar_slot: i32,
    held_item: ItemV4Ref<'_>,
    player_pos: [f32; 3],
    click_pos: [f32; 3],
    block_runtime_id: u32,
    client_prediction: u8,
) -> Vec<u8> {
    let mut w = Writer::with_capacity(96);
    w.write_zigzag32(0); // legacy_request_id
    w.write_bool(false); // legacy_transactions = None
    w.write_var_u32(0); // actions = empty
    w.write_zigzag32(action_type); // 0=click_block, 1=click_air
    w.write_u8(1); // trigger_type = player_input
    w.write_zigzag32(block_pos[0]);
    w.write_zigzag32(block_pos[1]);
    w.write_zigzag32(block_pos[2]);
    w.write_u8(face);
    w.write_zigzag32(hotbar_slot);
    w.write_u8(0); // hand = main_hand
    write_item_v4(&mut w, held_item);
    w.write_vec3f(player_pos);
    w.write_vec3f(click_pos);
    w.write_var_u32(block_runtime_id);
    w.write_u8(client_prediction); // 1=success for place, 0=failure for interact
    w.write_u8(0); // client_cooldown_state = off
    w.into_bytes()
}

/// Encode `inventory_transaction` (packet 30) with `transaction_type = 2 (item_use)` for 1.26.60.
/// `action_type`: 0=click_block, 1=click_air, 2=break_block, 3=attack
pub fn encode_inventory_transaction_use_item(
    action_type: i32,
    block_pos: [i32; 3],
    face: u8,
    hotbar_slot: i32,
    held_item: ItemV4Ref<'_>,
    player_pos: [f32; 3],
    click_pos: [f32; 3],
    block_runtime_id: u32,
) -> Vec<u8> {
    encode_inventory_transaction_use_item_hand(
        action_type,
        block_pos,
        face,
        hotbar_slot,
        0,
        held_item,
        player_pos,
        click_pos,
        block_runtime_id,
    )
}

/// Encode `inventory_transaction` (packet 30) with explicit `hand` (`0=main_hand`, `1=offhand`).
#[allow(clippy::too_many_arguments)]
pub fn encode_inventory_transaction_use_item_hand(
    action_type: i32,
    block_pos: [i32; 3],
    face: u8,
    hotbar_slot: i32,
    hand: u8,
    held_item: ItemV4Ref<'_>,
    player_pos: [f32; 3],
    click_pos: [f32; 3],
    block_runtime_id: u32,
) -> Vec<u8> {
    encode_inventory_transaction_use_item_full(
        action_type,
        1, // trigger_type = player_input
        block_pos,
        face,
        hotbar_slot,
        hand,
        held_item,
        player_pos,
        click_pos,
        block_runtime_id,
        0, // client_prediction = failure
    )
}

#[allow(clippy::too_many_arguments)]
pub fn encode_inventory_transaction_use_item_full(
    action_type: i32,
    trigger_type: u8,
    block_pos: [i32; 3],
    face: u8,
    hotbar_slot: i32,
    hand: u8,
    held_item: ItemV4Ref<'_>,
    player_pos: [f32; 3],
    click_pos: [f32; 3],
    block_runtime_id: u32,
    client_prediction: u8,
) -> Vec<u8> {
    let mut w = Writer::with_capacity(96);
    w.write_zigzag32(0); // legacy_request_id
    w.write_bool(false); // legacy_transactions = None
    w.write_var_u32(2); // item_use
    w.write_var_u32(0); // actions = empty
    w.write_zigzag32(action_type);
    w.write_u8(trigger_type);
    w.write_zigzag32(block_pos[0]);
    w.write_zigzag32(block_pos[1]);
    w.write_zigzag32(block_pos[2]);
    w.write_u8(face);
    w.write_zigzag32(hotbar_slot);
    w.write_u8(hand); // 0=main_hand, 1=offhand
    write_item_v4(&mut w, held_item);
    w.write_vec3f(player_pos);
    w.write_vec3f(click_pos);
    w.write_var_u32(block_runtime_id);
    w.write_u8(client_prediction);
    w.write_u8(0); // client_cooldown_state = off
    wrap_packet(id::INVENTORY_TRANSACTION, w.as_slice())
}

/// Encode `inventory_transaction` (packet 30) with `transaction_type = 4 (item_release)` for eating/bow release.
/// `action_type`: 0=release, 1=consume
pub fn encode_inventory_transaction_item_release(
    action_type: i32,
    hotbar_slot: i32,
    held_item: ItemV4Ref<'_>,
    head_pos: [f32; 3],
) -> Vec<u8> {
    encode_inventory_transaction_item_release_hand(action_type, hotbar_slot, 0, held_item, head_pos)
}

pub fn encode_inventory_transaction_item_release_hand(
    action_type: i32,
    hotbar_slot: i32,
    hand: u8,
    held_item: ItemV4Ref<'_>,
    head_pos: [f32; 3],
) -> Vec<u8> {
    let mut w = Writer::with_capacity(64);
    w.write_zigzag32(0); // legacy_request_id
    w.write_bool(false); // legacy_transactions = None
    w.write_var_u32(4); // item_release
    w.write_var_u32(0); // actions = empty
    w.write_zigzag32(action_type); // 0=release, 1=consume
    w.write_zigzag32(hotbar_slot);
    write_item_v4(&mut w, held_item);
    w.write_vec3f(head_pos);
    w.write_u8(hand); // 0=main_hand, 1=offhand
    wrap_packet(id::INVENTORY_TRANSACTION, w.as_slice())
}

/// Encode `inventory_transaction` (packet 30) with `transaction_type = 3 (item_use_on_entity)`.
/// `action_type`: 0=interact, 1=attack
pub fn encode_inventory_transaction_use_item_on_entity(
    entity_runtime_id: u64,
    action_type: i32,
    hotbar_slot: i32,
    held_item: ItemV4Ref<'_>,
    player_pos: [f32; 3],
    click_pos: [f32; 3],
) -> Vec<u8> {
    let mut w = Writer::with_capacity(96);
    w.write_zigzag32(0); // legacy_request_id
    w.write_bool(false); // legacy_transactions = None
    w.write_var_u32(3); // item_use_on_entity
    w.write_var_u32(0); // actions = empty
    w.write_var_u64(entity_runtime_id);
    w.write_zigzag32(action_type);
    w.write_zigzag32(hotbar_slot);
    w.write_u8(0); // hand = main_hand
    write_item_v4(&mut w, held_item);
    w.write_vec3f(player_pos);
    w.write_vec3f(click_pos);
    wrap_packet(id::INVENTORY_TRANSACTION, w.as_slice())
}

/// Encode `respawn` (packet 45) with `state = 2` (client_ready_to_spawn).
pub fn encode_respawn(position: [f32; 3], runtime_entity_id: u64) -> Vec<u8> {
    let mut w = Writer::with_capacity(24);
    w.write_vec3f(position);
    w.write_u8(2); // client_ready_to_spawn
    w.write_var_u64(runtime_entity_id);
    wrap_packet(id::RESPAWN, w.as_slice())
}

fn nbt_net_str(w: &mut Writer, key: &str, val: &str) {
    w.write_u8(8); // TAG_String
    w.write_string(key);
    w.write_string(val);
}

fn nbt_net_byte(w: &mut Writer, key: &str, val: u8) {
    w.write_u8(1); // TAG_Byte
    w.write_string(key);
    w.write_u8(val);
}

fn nbt_net_int(w: &mut Writer, key: &str, val: i32) {
    w.write_u8(3); // TAG_Int
    w.write_string(key);
    w.write_zigzag32(val);
}

fn nbt_net_long(w: &mut Writer, key: &str, val: i64) {
    w.write_u8(4); // TAG_Long
    w.write_string(key);
    w.write_zigzag64(val);
}

fn write_sign_side_nbt(w: &mut Writer, side_name: &str, text: &str) {
    w.write_u8(10); // TAG_Compound
    w.write_string(side_name);
    nbt_net_byte(w, "HideGlowOutline", 0);
    nbt_net_byte(w, "IgnoreLighting", 0);
    nbt_net_byte(w, "PersistFormatting", 1);
    nbt_net_int(w, "SignTextColor", -16_777_216);
    nbt_net_str(w, "Text", text);
    nbt_net_str(w, "TextOwner", "");
    w.write_u8(0); // TAG_End
}

/// Encode `block_entity_data` (packet 56) for Bedrock 1.26.60 Sign editing.
pub fn encode_sign_block_entity_data(
    x: i32,
    y: i32,
    z: i32,
    lines: &[String; 4],
    is_front: bool,
) -> Vec<u8> {
    let mut w = Writer::with_capacity(256);
    w.write_zigzag32(x);
    w.write_zigzag32(y);
    w.write_zigzag32(z);
    // Network NBT root compound
    w.write_u8(10); // TAG_Compound
    w.write_string("");
    nbt_net_str(&mut w, "id", "Sign");
    nbt_net_int(&mut w, "x", x);
    nbt_net_int(&mut w, "y", y);
    nbt_net_int(&mut w, "z", z);
    nbt_net_byte(&mut w, "IsWaxed", 0);
    nbt_net_long(&mut w, "LockedForEditingBy", -1);
    let joined = lines.join("\n");
    if is_front {
        write_sign_side_nbt(&mut w, "FrontText", &joined);
        write_sign_side_nbt(&mut w, "BackText", "");
    } else {
        write_sign_side_nbt(&mut w, "FrontText", "");
        write_sign_side_nbt(&mut w, "BackText", &joined);
    }
    w.write_u8(0); // TAG_End root
    wrap_packet(id::BLOCK_ENTITY_DATA, w.as_slice())
}

/// Encode a single `ItemStackRequest` body (without packet ID or requests array count),
/// used BOTH inside `player_auth_input.item_stack_request` (when no container is open!)
/// and wrapped inside `packet_item_stack_request` (when a container IS open).
pub fn encode_single_item_stack_request(
    request_id: i32,
    is_swap: bool,
    count: u8,
    src_container_id: u8,
    src_slot: u8,
    src_stack_id: i32,
    dst_container_id: u8,
    dst_slot: u8,
    dst_stack_id: i32,
) -> Vec<u8> {
    let mut w = Writer::with_capacity(64);
    w.write_zigzag32(request_id);
    w.write_var_u32(1); // 1 action
    if is_swap {
        w.write_var_u32(2); // type_id = swap
        w.write_u8(0); // legacy_type_id (1.26.60!)
    } else {
        w.write_var_u32(0); // type_id = take
        w.write_u8(0); // legacy_type_id (1.26.60!)
        w.write_u8(count.max(1));
    }
    // source StackRequestSlotInfo: FullContainerName + slot(u8) + stack_id(li32)
    w.write_u8(src_container_id);
    w.write_bool(false); // dynamic_container_id = None
    w.write_u8(src_slot);
    w.write_i32_le(src_stack_id);
    // destination StackRequestSlotInfo: FullContainerName + slot(u8) + stack_id(li32)
    w.write_u8(dst_container_id);
    w.write_bool(false);
    w.write_u8(dst_slot);
    w.write_i32_le(dst_stack_id);
    w.write_var_u32(0); // custom_names
    w.write_i32_le(0); // cause
    w.into_bytes()
}

/// Encode a single `ItemStackRequest` Drop action (Bedrock 1.26.60: type_id = 3 `drop`),
/// suitable for embedding inside `player_auth_input.item_stack_request`.
pub fn encode_single_item_stack_drop(
    request_id: i32,
    count: u8,
    src_container_id: u8,
    src_slot: u8,
    src_stack_id: i32,
    randomly: bool,
) -> Vec<u8> {
    let mut w = Writer::with_capacity(48);
    w.write_zigzag32(request_id);
    w.write_var_u32(1); // 1 action
    w.write_var_u32(3); // type_id = drop
    w.write_u8(0); // legacy_type_id (1.26.60!)
    w.write_u8(count.max(1));
    w.write_u8(src_container_id);
    w.write_bool(false); // dynamic_container_id = None
    w.write_u8(src_slot);
    w.write_i32_le(src_stack_id);
    w.write_bool(randomly);
    w.write_var_u32(0); // custom_names
    w.write_i32_le(0); // cause
    w.into_bytes()
}

/// Encode `item_stack_request` packet (147) wrapping one `ItemStackRequest`.
pub fn encode_item_stack_move(
    request_id: i32,
    is_swap: bool,
    count: u8,
    src_container_id: u8,
    src_slot: u8,
    src_stack_id: i32,
    dst_container_id: u8,
    dst_slot: u8,
    dst_stack_id: i32,
) -> Vec<u8> {
    let single = encode_single_item_stack_request(
        request_id, is_swap, count, src_container_id, src_slot, src_stack_id, dst_container_id, dst_slot, dst_stack_id,
    );
    let mut w = Writer::with_capacity(single.len() + 4);
    w.write_var_u32(1); // 1 request
    w.write_bytes(&single);
    wrap_packet(id::ITEM_STACK_REQUEST, w.as_slice())
}

#[derive(Debug, Clone)]
pub struct DecodedAddEntity {
    pub unique_id: i64,
    pub runtime_id: u64,
    pub entity_type: String,
    pub position: [f32; 3],
    pub yaw: f32,
}

/// Decode `add_entity` (packet 13, Bedrock 1.26.60) for real-time mob/entity tracking (Mob Grinder & Scripting API).
pub fn decode_add_entity(body: &[u8]) -> Result<DecodedAddEntity> {
    let mut r = Reader::new(body);
    let unique_id = r.read_zigzag64()?;
    let runtime_id = r.read_var_u64()?;
    let raw_type = r.read_string()?;
    let position = r.read_vec3f()?;
    let _velocity = r.read_vec3f()?;
    let _pitch = r.read_f32_le().unwrap_or(0.0);
    let yaw = r.read_f32_le().unwrap_or(0.0);
    let clean_type = raw_type.strip_prefix("minecraft:").unwrap_or(&raw_type).to_ascii_lowercase();
    Ok(DecodedAddEntity {
        unique_id,
        runtime_id,
        entity_type: clean_type,
        position,
        yaw,
    })
}

#[derive(Debug, Clone)]
pub struct DecodedMoveEntityAbsolute {
    pub runtime_id: u64,
    pub position: [f32; 3],
    pub yaw: f32,
}

/// Decode `move_entity_absolute` (packet 18, Bedrock 1.26.60).
pub fn decode_move_entity_absolute(body: &[u8]) -> Result<DecodedMoveEntityAbsolute> {
    let mut r = Reader::new(body);
    let runtime_id = r.read_var_u64()?;
    let _flags = r.read_u8()?;
    let position = r.read_vec3f()?;
    let _pitch_b = r.read_u8().unwrap_or(0);
    let yaw_b = r.read_u8().unwrap_or(0);
    let yaw = (yaw_b as f32) * (360.0 / 256.0);
    Ok(DecodedMoveEntityAbsolute {
        runtime_id,
        position,
        yaw,
    })
}

#[derive(Debug)]
pub struct DecodedNetworkSettings {
    pub compression_threshold: u16,
    pub compression_algorithm: u16,
}

pub fn decode_network_settings(body: &[u8]) -> Result<DecodedNetworkSettings> {
    let mut r = Reader::new(body);
    let compression_threshold = r.read_u16_le()?;
    let compression_algorithm = r.read_u16_le()?;
    Ok(DecodedNetworkSettings {
        compression_threshold,
        compression_algorithm,
    })
}

#[derive(Debug)]
pub struct DecodedStartGame {
    pub entity_id: i64,
    pub runtime_entity_id: u64,
    pub position: [f32; 3],
    pub pitch: f32,
    pub yaw: f32,
    pub dimension: i32,
    pub block_properties: Vec<(String, usize)>,
    pub block_network_ids_are_hashes: bool,
}

/// Parse one custom block's Network-NBT root compound and count its state permutations
/// (`properties[*].enum` list lengths multiplied together, matching Bedrock 1.18.30+ / GeyserMC).
fn parse_custom_block_state_count_nbt(r: &mut Reader<'_>) -> Result<usize> {
    let root_tag = r.read_u8()?;
    if root_tag == 0 {
        return Ok(1);
    }
    if root_tag != 10 {
        skip_network_nbt_payload(r, root_tag, 0)?;
        return Ok(1);
    }
    let root_name_len = r.read_var_u32()? as usize;
    r.skip(root_name_len)?;
    let mut total: usize = 1;
    loop {
        let tag = r.read_u8()?;
        if tag == 0 {
            break;
        }
        let klen = r.read_var_u32()? as usize;
        let kbytes = r.read_bytes(klen)?;
        if tag == 9 && kbytes == b"properties" {
            let elem_tag = r.read_u8()?;
            let n = r.read_zigzag32()?.max(0) as usize;
            for _ in 0..n {
                if elem_tag == 10 {
                    // Each property compound may contain `"enum": List<...>`
                    loop {
                        let ptag = r.read_u8()?;
                        if ptag == 0 {
                            break;
                        }
                        let pklen = r.read_var_u32()? as usize;
                        let pkbytes = r.read_bytes(pklen)?;
                        if ptag == 9 && pkbytes == b"enum" {
                            let enum_elem = r.read_u8()?;
                            let enum_len = r.read_zigzag32()?.max(0) as usize;
                            if enum_len > 0 {
                                total = total.saturating_mul(enum_len);
                            }
                            for _ in 0..enum_len {
                                skip_network_nbt_payload(r, enum_elem, 2)?;
                            }
                        } else {
                            skip_network_nbt_payload(r, ptag, 2)?;
                        }
                    }
                } else {
                    skip_network_nbt_payload(r, elem_tag, 1)?;
                }
            }
        } else if tag == 9 && kbytes == b"traits" {
            let elem_tag = r.read_u8()?;
            let n = r.read_zigzag32()?.max(0) as usize;
            for _ in 0..n {
                if elem_tag == 10 {
                    loop {
                        let ttag = r.read_u8()?;
                        if ttag == 0 {
                            break;
                        }
                        let tklen = r.read_var_u32()? as usize;
                        let tkbytes = r.read_bytes(tklen)?;
                        if ttag == 10 && tkbytes == b"enabled_states" {
                            loop {
                                let stag = r.read_u8()?;
                                if stag == 0 {
                                    break;
                                }
                                let sklen = r.read_var_u32()? as usize;
                                let skbytes = r.read_bytes(sklen)?;
                                if stag == 1 {
                                    let on = r.read_u8()? != 0;
                                    if on {
                                        if skbytes == b"minecraft:cardinal_direction" {
                                            total = total.saturating_mul(4);
                                        } else if skbytes == b"minecraft:facing_direction"
                                            || skbytes == b"minecraft:block_face"
                                        {
                                            total = total.saturating_mul(6);
                                        } else if skbytes == b"minecraft:vertical_half" {
                                            total = total.saturating_mul(2);
                                        }
                                    }
                                } else {
                                    skip_network_nbt_payload(r, stag, 3)?;
                                }
                            }
                        } else {
                            skip_network_nbt_payload(r, ttag, 2)?;
                        }
                    }
                } else {
                    skip_network_nbt_payload(r, elem_tag, 1)?;
                }
            }
        } else {
            skip_network_nbt_payload(r, tag, 1)?;
        }
    }
    Ok(total.max(1))
}

fn decode_start_game_tail(r: &mut Reader<'_>) -> Result<(Vec<(String, usize)>, bool)> {
    let _generator = r.read_zigzag32()?;
    let _world_gamemode = r.read_zigzag32()?;
    let _hardcore = r.read_bool()?;
    let _difficulty = r.read_zigzag32()?;
    let _spawn_pos = r.read_block_coords()?;
    let _ach_disabled = r.read_bool()?;
    let _editor_world_type = r.read_zigzag32()?;
    let _created_in_editor = r.read_bool()?;
    let _exported_from_editor = r.read_bool()?;
    let _editor_mig = r.read_u8()?;
    let _day_cycle_stop = r.read_zigzag32()?;
    let _edu_offer = r.read_var_u32()?;
    let _edu_enabled = r.read_bool()?;
    let _edu_uuid = r.read_string()?;
    let _rain = r.read_f32_le()?;
    let _lightning = r.read_f32_le()?;
    let _plat_locked = r.read_bool()?;
    let _is_mp = r.read_bool()?;
    let _lan = r.read_bool()?;
    let _xbl_mode = r.read_var_u32()?;
    let _plat_mode = r.read_var_u32()?;
    let _cmds = r.read_bool()?;
    let _tp_req = r.read_bool()?;
    // gamerules (GameRuleI32[])
    let gr_cnt = r.read_var_u32()?.min(256);
    for _ in 0..gr_cnt {
        let _name = r.read_string()?;
        let _editable = r.read_bool()?;
        let gtype = r.read_var_u32()?;
        match gtype {
            1 => { let _ = r.read_bool()?; }
            2 => { let _ = r.read_i32_le()?; }
            3 => { let _ = r.read_f32_le()?; }
            _ => {}
        }
    }
    // experiments (i32_le count)
    let exp_cnt = r.read_i32_le()?.clamp(0, 256);
    for _ in 0..exp_cnt {
        let _ename = r.read_string()?;
        let _een = r.read_bool()?;
    }
    let _exp_prev = r.read_bool()?;
    let _bonus_chest = r.read_bool()?;
    let _map_en = r.read_bool()?;
    let _perm = r.read_u8()?;
    let _chunk_tick = r.read_i32_le()?;
    let _locked_bp = r.read_bool()?;
    let _locked_rp = r.read_bool()?;
    let _from_locked_wt = r.read_bool()?;
    let _msa_only = r.read_bool()?;
    let _from_wt = r.read_bool()?;
    let _wt_opt_locked = r.read_bool()?;
    let _v1_vill = r.read_bool()?;
    let _persona_dis = r.read_bool()?;
    let _cskin_dis = r.read_bool()?;
    let _emote_muted = r.read_bool()?;
    let _game_ver = r.read_string()?;
    let _lim_w = r.read_i32_le()?;
    let _lim_l = r.read_i32_le()?;
    let _new_nether = r.read_bool()?;
    let _edu_btn = r.read_string()?;
    let _edu_uri = r.read_string()?;
    let _exp_override = r.read_bool()?;
    let _chat_restr = r.read_u8()?;
    let _dis_interact = r.read_bool()?;
    let _editor_policy = r.read_zigzag32()?;
    let _anon_drops = r.read_bool()?;
    let _level_id = r.read_string()?;
    let _world_name = r.read_string()?;
    let _prem_wt_id = r.read_string()?;
    let _is_trial = r.read_bool()?;
    let _rewind = r.read_zigzag32()?;
    let _sa_break = r.read_bool()?;
    let _cur_tick = r.read_i64_le()?;
    let _ench_seed = r.read_zigzag32()?;

    // field 67: block_properties (BlockProperties)
    let bp_cnt = r.read_var_u32()?.min(8192);
    let mut block_properties = Vec::with_capacity(bp_cnt as usize);
    for _ in 0..bp_cnt {
        let name = r.read_string()?;
        let cnt = parse_custom_block_state_count_nbt(r)?;
        block_properties.push((name, cnt));
    }

    let _mp_corr_id = r.read_string()?;
    let _sa_inv = r.read_bool()?;
    let _engine = r.read_string()?;
    skip_network_nbt_root(r)?; // property_data
    let _pal_checksum = r.read_u64_le()?;
    let _wt_uuid = r.read_uuid()?;
    let _cs_gen = r.read_bool()?;
    let block_network_ids_are_hashes = r.read_bool()?;

    Ok((block_properties, block_network_ids_are_hashes))
}

pub fn decode_start_game(body: &[u8]) -> Result<DecodedStartGame> {
    let mut r = Reader::new(body);
    let entity_id = r.read_zigzag64()?;
    let runtime_entity_id = r.read_var_u64()?;
    let _gamemode = r.read_zigzag32()?;
    let position = r.read_vec3f()?;
    let rot = r.read_vec2f()?;
    let _seed = r.read_u64_le()?;
    let _biome_type = r.read_i16_le()?;
    let _biome_name = r.read_string()?;
    let dimension = r.read_zigzag32()?;
    let (block_properties, block_network_ids_are_hashes) =
        decode_start_game_tail(&mut r).unwrap_or_default();
    Ok(DecodedStartGame {
        entity_id,
        runtime_entity_id,
        position,
        pitch: rot[0],
        yaw: rot[1],
        dimension,
        block_properties,
        block_network_ids_are_hashes,
    })
}

#[derive(Debug)]
pub struct DecodedText {
    pub source_name: String,
    pub message: String,
    pub params: Vec<String>,
}

pub fn decode_text(body: &[u8]) -> Result<DecodedText> {
    let mut r = Reader::new(body);
    let _needs_tr = r.read_bool()?;
    let _category = r.read_u8()?;
    let kind = r.read_u8()?;
    let mut source_name = String::new();
    let mut params = Vec::new();
    let message = match kind {
        1 | 7 | 8 => {
            source_name = r.read_string()?;
            r.read_string()?
        }
        2 | 3 | 4 => {
            let m = r.read_string()?;
            let cnt = r.read_var_u32()?.min(16);
            for _ in 0..cnt {
                params.push(r.read_string()?);
            }
            m
        }
        _ => r.read_string()?,
    };
    Ok(DecodedText { source_name, message, params })
}

#[derive(Debug)]
pub struct DecodedMovePlayer {
    pub runtime_id: u64,
    pub position: [f32; 3],
    pub pitch: f32,
    pub yaw: f32,
    pub head_yaw: f32,
    pub mode: u8,
    pub on_ground: bool,
}

pub fn decode_move_player(body: &[u8]) -> Result<DecodedMovePlayer> {
    let mut r = Reader::new(body);
    let runtime_id = r.read_var_u32()? as u64;
    let position = r.read_vec3f()?;
    let pitch = r.read_f32_le()?;
    let yaw = r.read_f32_le()?;
    let head_yaw = r.read_f32_le()?;
    let mode = r.read_u8()?;
    let on_ground = r.read_bool()?;
    Ok(DecodedMovePlayer {
        runtime_id,
        position,
        pitch,
        yaw,
        head_yaw,
        mode,
        on_ground,
    })
}

#[derive(Debug)]
pub struct DecodedCorrectMovePrediction {
    pub prediction_type: u8,
    pub position: [f32; 3],
    pub delta: [f32; 3],
    pub on_ground: bool,
    pub tick: u64,
}

pub fn decode_correct_player_move_prediction(body: &[u8]) -> Result<DecodedCorrectMovePrediction> {
    let mut r = Reader::new(body);
    let prediction_type = r.read_u8()?;
    let position = r.read_vec3f()?;
    let delta = r.read_vec3f()?;
    let _rotation = r.read_vec2f()?;
    if r.read_bool()? {
        let _ang_vel = r.read_f32_le()?;
    }
    let on_ground = r.read_bool()?;
    let tick = r.read_var_u64().unwrap_or(0);
    Ok(DecodedCorrectMovePrediction {
        prediction_type,
        position,
        delta,
        on_ground,
        tick,
    })
}

#[derive(Debug, Clone)]
pub struct DecodedMobEffect {
    pub runtime_entity_id: u64,
    pub event_id: u8, // 1=add, 2=modify, 3=remove
    pub effect_id: i32,
    pub amplifier: i32,
    pub duration_ticks: i32,
}

pub fn decode_mob_effect(body: &[u8]) -> Result<DecodedMobEffect> {
    let mut r = Reader::new(body);
    let runtime_entity_id = r.read_var_u64()?;
    let event_id = r.read_u8()?;
    let effect_id = r.read_zigzag32()?;
    let amplifier = r.read_zigzag32()?;
    let _particles = r.read_bool()?;
    let duration_ticks = r.read_zigzag32()?;
    Ok(DecodedMobEffect {
        runtime_entity_id,
        event_id,
        effect_id,
        amplifier,
        duration_ticks,
    })
}

pub fn decode_set_entity_motion(body: &[u8]) -> Result<(u64, [f32; 3])> {
    let mut r = Reader::new(body);
    let runtime_entity_id = r.read_var_u64()?;
    let velocity = r.read_vec3f()?;
    Ok((runtime_entity_id, velocity))
}

/// Decode `block_entity_data` (packet 56) for Sign / HangingSign NBT.
/// Supports both Bedrock 1.20+ (`FrontText.Text` / `BackText.Text`) and legacy (`Text` / `Text1..4`).
/// Returns `Ok(Some((pos, front_lines, back_lines)))` when the block entity carries sign text.
pub fn decode_sign_block_entity_data(body: &[u8]) -> Result<Option<([i32; 3], [String; 4], [String; 4])>> {
    let mut r = Reader::new(body);
    let pos = r.read_block_coords()?;
    let root_tag = r.read_u8()?;
    if root_tag != 10 {
        return Ok(None);
    }
    let root_name_len = r.read_var_u32()? as usize;
    r.skip(root_name_len)?;

    let mut is_sign = false;
    let mut front_raw: Option<String> = None;
    let mut back_raw: Option<String> = None;
    let mut legacy_raw: Option<String> = None;
    let mut legacy_lines: [Option<String>; 4] = [None, None, None, None];

    fn read_sign_side_text(r: &mut Reader<'_>) -> Result<Option<String>> {
        let mut text = None;
        loop {
            let tag = r.read_u8()?;
            if tag == 0 {
                break;
            }
            let klen = r.read_var_u32()? as usize;
            let kbytes = r.read_bytes(klen)?;
            if tag == 8 && kbytes == b"Text" {
                text = Some(r.read_string()?);
            } else {
                skip_network_nbt_payload(r, tag, 2)?;
            }
        }
        Ok(text)
    }

    loop {
        let tag = r.read_u8()?;
        if tag == 0 {
            break;
        }
        let klen = r.read_var_u32()? as usize;
        let kbytes = r.read_bytes(klen)?;
        if tag == 8 && kbytes == b"id" {
            let id_val = r.read_string()?;
            let low = id_val.to_ascii_lowercase();
            if low.contains("sign") {
                is_sign = true;
            }
        } else if tag == 10 && kbytes == b"FrontText" {
            is_sign = true;
            front_raw = read_sign_side_text(&mut r)?;
        } else if tag == 10 && kbytes == b"BackText" {
            is_sign = true;
            back_raw = read_sign_side_text(&mut r)?;
        } else if tag == 8 && kbytes == b"Text" {
            legacy_raw = Some(r.read_string()?);
        } else if tag == 8 && kbytes == b"Text1" {
            legacy_lines[0] = Some(r.read_string()?);
        } else if tag == 8 && kbytes == b"Text2" {
            legacy_lines[1] = Some(r.read_string()?);
        } else if tag == 8 && kbytes == b"Text3" {
            legacy_lines[2] = Some(r.read_string()?);
        } else if tag == 8 && kbytes == b"Text4" {
            legacy_lines[3] = Some(r.read_string()?);
        } else {
            skip_network_nbt_payload(&mut r, tag, 1)?;
        }
    }

    if !is_sign && front_raw.is_none() && back_raw.is_none() && legacy_raw.is_none() && legacy_lines.iter().all(|l| l.is_none()) {
        return Ok(None);
    }

    fn split_4_lines(s: &str) -> [String; 4] {
        let mut out: [String; 4] = Default::default();
        for (i, part) in s.split('\n').take(4).enumerate() {
            // Strip § formatting codes cleanly so the Sign Editor input shows readable server text
            let mut clean = String::with_capacity(part.len());
            let mut chars = part.chars().peekable();
            while let Some(c) = chars.next() {
                if c == '§' {
                    let _ = chars.next();
                } else if c != '\r' {
                    clean.push(c);
                }
            }
            out[i] = clean;
        }
        out
    }

    let front = if let Some(ref f) = front_raw {
        split_4_lines(f)
    } else if let Some(ref l) = legacy_raw {
        split_4_lines(l)
    } else if legacy_lines.iter().any(|x| x.is_some()) {
        let joined = legacy_lines
            .iter()
            .map(|x| x.as_deref().unwrap_or(""))
            .collect::<Vec<_>>()
            .join("\n");
        split_4_lines(&joined)
    } else {
        Default::default()
    };
    let back = back_raw.as_deref().map(split_4_lines).unwrap_or_default();
    Ok(Some((pos, front, back)))
}

/// Decode `update_subchunk_blocks` (packet 172) primary layer (`blocks` array).
/// Returns `(world_block_pos, block_runtime_id)` pairs.
pub fn decode_update_subchunk_blocks(body: &[u8]) -> Result<Vec<([i32; 3], u32)>> {
    let mut r = Reader::new(body);
    let _cx = r.read_zigzag32()?;
    let _cy = r.read_zigzag32()?;
    let _cz = r.read_zigzag32()?;
    let count = r.read_var_u32()?.min(4096) as usize;
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        let pos = r.read_block_coords()?;
        let rid = r.read_var_u32()?;
        let _flags = r.read_var_u32()?;
        let _entity_uid = r.read_zigzag64()?;
        let _transition = r.read_var_u32()?;
        out.push((pos, rid));
    }
    Ok(out)
}

#[derive(Debug)]
pub struct DecodedSkinRecord {
    pub is_add: bool,
    pub uuid: String,
    pub username: String,
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    pub is_persona: bool,
}

/// Decode Bedrock 1.26.60 `player_list` records (extracting real-time player skins & removes).
pub fn decode_player_list(body: &[u8]) -> Vec<DecodedSkinRecord> {
    let mut out = Vec::new();
    let mut r = Reader::new(body);
    let Ok(count) = r.read_var_u32() else { return out };
    let max_n = count.min(256);
    for _ in 0..max_n {
        let Ok(rec_type) = r.read_var_u32() else { break };
        let Ok(_legacy) = r.read_u8() else { break };
        if rec_type == 0 {
            // remove
            if let Ok(u) = r.read_uuid() {
                out.push(DecodedSkinRecord {
                    is_add: false,
                    uuid: u.to_string(),
                    username: String::new(),
                    width: 0,
                    height: 0,
                    rgba: Vec::new(),
                    is_persona: false,
                });
            }
            continue;
        }
        // add
        let Ok(uuid) = r.read_uuid() else { break };
        let Ok(_eid) = r.read_zigzag64() else { break };
        let Ok(username) = r.read_string() else { break };
        let Ok(_xuid) = r.read_string() else { break };
        let Ok(_pfid) = r.read_string() else { break };
        let Ok(_pcid) = r.read_string() else { break };
        let Ok(_plat) = r.read_i32_le() else { break };

        // Skin struct
        let Ok(skin_id) = r.read_string() else { break };
        let Ok(_skin_rp) = r.read_string() else { break };
        let Ok(w) = r.read_i32_le() else { break };
        let Ok(h) = r.read_i32_le() else { break };
        let Ok(data) = r.read_byte_array() else { break };
        let is_persona = skin_id.starts_with("persona") || w > 128 || h > 128;
        out.push(DecodedSkinRecord {
            is_add: true,
            uuid: uuid.to_string(),
            username,
            width: w.max(0) as u32,
            height: h.max(0) as u32,
            rgba: data.to_vec(),
            is_persona,
        });
        // Skip remainder of Skin + trailing fields cleanly; if partial, stop gracefully
        let Ok(anim_cnt) = r.read_var_u32() else { break };
        let mut ok_skip = true;
        for _ in 0..anim_cnt.min(16) {
            if r.skip(8).is_err() || r.read_byte_array().is_err() || r.read_var_u32().is_err() || r.skip(4).is_err() || r.read_var_u32().is_err() {
                ok_skip = false;
                break;
            }
        }
        if !ok_skip { break; }
        // cape_data (SkinImage) + 5 strings + arm_size(u8) + skin_color(i32)
        if r.skip(8).is_err() || r.read_byte_array().is_err() { break; }
        for _ in 0..5 { if r.read_string().is_err() { ok_skip = false; break; } }
        if !ok_skip || r.skip(5).is_err() { break; }
        // personal_pieces
        let Ok(pp_cnt) = r.read_var_u32() else { break };
        for _ in 0..pp_cnt.min(64) {
            if r.read_string().is_err() || r.read_string().is_err() || r.skip(17).is_err() || r.read_string().is_err() {
                ok_skip = false;
                break;
            }
        }
        if !ok_skip { break; }
        // piece_tint_colors
        let Ok(pt_cnt) = r.read_var_u32() else { break };
        for _ in 0..pt_cnt.min(64) {
            if r.read_string().is_err() || r.skip(16).is_err() {
                ok_skip = false;
                break;
            }
        }
        if !ok_skip { break; }
        // 5 bools + 2 strings (Skin tail) + 3 bools + player_color(i32)
        if r.skip(5).is_err() || r.read_string().is_err() || r.read_string().is_err() || r.skip(7).is_err() {
            break;
        }
    }
    out
}

pub fn decode_player_skin(body: &[u8]) -> Option<DecodedSkinRecord> {
    let mut r = Reader::new(body);
    let uuid = r.read_uuid().ok()?;
    let skin_id = r.read_string().ok()?;
    let _rp = r.read_string().ok()?;
    let w = r.read_i32_le().ok()?;
    let h = r.read_i32_le().ok()?;
    let data = r.read_byte_array().ok()?;
    let is_persona = skin_id.starts_with("persona") || w > 128 || h > 128;
    Some(DecodedSkinRecord {
        is_add: true,
        uuid: uuid.to_string(),
        username: String::new(),
        width: w.max(0) as u32,
        height: h.max(0) as u32,
        rgba: data.to_vec(),
        is_persona,
    })
}

// ========================================================================= //
// Bedrock 1.26.60 World (LevelChunk / SubChunk), Inventory (ItemV4), Registry & Attributes
// ========================================================================= //

#[derive(Debug)]
pub struct DecodedLevelChunk {
    pub x: i32,
    pub z: i32,
    pub dimension: i32,
    pub sub_chunk_count: u32,
    pub highest_subchunk_count: Option<i32>,
    pub cache_enabled: bool,
    pub payload: Vec<u8>,
}

pub fn decode_level_chunk(body: &[u8]) -> Result<DecodedLevelChunk> {
    let mut r = Reader::new(body);
    let x = r.read_zigzag32()?;
    let z = r.read_zigzag32()?;
    let dimension = r.read_zigzag32()?;
    let sub_chunk_count = r.read_var_u32()?;
    let highest_subchunk_count = if r.read_bool()? {
        Some(r.read_zigzag32()?)
    } else {
        None
    };
    let cache_enabled = r.read_bool()?;
    let blob_cnt = r.read_var_u32()?.min(256);
    for _ in 0..blob_cnt {
        r.skip(8)?;
    }
    let payload = r.read_byte_array()?.to_vec();
    Ok(DecodedLevelChunk {
        x,
        z,
        dimension,
        sub_chunk_count,
        highest_subchunk_count,
        cache_enabled,
        payload,
    })
}

#[derive(Debug)]
pub struct DecodedSubChunkItem {
    pub dx: i8,
    pub dy: i8,
    pub dz: i8,
    pub result: u8,
    pub payload: Vec<u8>,
}

#[derive(Debug)]
pub struct DecodedSubChunkBatch {
    pub dimension: i32,
    pub origin: [i32; 3],
    pub entries: Vec<DecodedSubChunkItem>,
}

fn skip_heightmap_option(r: &mut Reader<'_>) -> Result<()> {
    let has_hm = r.read_bool()?;
    if has_hm {
        for _ in 0..16 {
            let n = r.read_var_u32()?.min(64) as usize;
            r.skip(n)?;
        }
    }
    Ok(())
}

pub fn decode_subchunk(body: &[u8]) -> Result<DecodedSubChunkBatch> {
    let mut r = Reader::new(body);
    let _cache_enabled = r.read_bool()?;
    let dimension = r.read_zigzag32()?;
    let ox = r.read_i32_le()?;
    let oy = r.read_i32_le()?;
    let oz = r.read_i32_le()?;
    let count = r.read_var_u32()?.min(128);
    let mut entries = Vec::with_capacity(count as usize);
    for _ in 0..count {
        let dx = r.read_u8()? as i8;
        let dy = r.read_u8()? as i8;
        let dz = r.read_u8()? as i8;
        let result = r.read_u8()?;
        let payload = if r.read_bool()? {
            r.read_byte_array()?.to_vec()
        } else {
            Vec::new()
        };
        let _hm_type = r.read_u8()?;
        skip_heightmap_option(&mut r)?;
        let _rhm_type = r.read_u8()?;
        skip_heightmap_option(&mut r)?;
        if r.read_bool()? {
            r.skip(8)?; // optional blob_id
        }
        entries.push(DecodedSubChunkItem {
            dx,
            dy,
            dz,
            result,
            payload,
        });
    }
    Ok(DecodedSubChunkBatch {
        dimension,
        origin: [ox, oy, oz],
        entries,
    })
}

/// Skip a Bedrock Network-NBT value (varint string lengths, zigzag32 ints, zigzag64 longs).
fn skip_network_nbt_payload(r: &mut Reader<'_>, tag: u8, depth: u8) -> Result<()> {
    if depth > 32 {
        anyhow::bail!("NBT depth limit");
    }
    match tag {
        0 => Ok(()),
        1 => r.skip(1),
        2 => r.skip(2),
        3 => {
            let _ = r.read_zigzag32()?;
            Ok(())
        }
        4 => {
            let _ = r.read_zigzag64()?;
            Ok(())
        }
        5 => r.skip(4),
        6 => r.skip(8),
        7 => {
            let n = r.read_zigzag32()?.max(0) as usize;
            r.skip(n)
        }
        8 => {
            let n = r.read_var_u32()? as usize;
            r.skip(n)
        }
        9 => {
            let elem = r.read_u8()?;
            let n = r.read_zigzag32()?.max(0) as usize;
            for _ in 0..n {
                skip_network_nbt_payload(r, elem, depth + 1)?;
            }
            Ok(())
        }
        10 => {
            loop {
                let t = r.read_u8()?;
                if t == 0 {
                    break;
                }
                let klen = r.read_var_u32()? as usize;
                r.skip(klen)?;
                skip_network_nbt_payload(r, t, depth + 1)?;
            }
            Ok(())
        }
        11 => {
            let n = r.read_zigzag32()?.max(0) as usize;
            for _ in 0..n {
                let _ = r.read_zigzag32()?;
            }
            Ok(())
        }
        12 => {
            let n = r.read_zigzag32()?.max(0) as usize;
            for _ in 0..n {
                let _ = r.read_zigzag64()?;
            }
            Ok(())
        }
        _ => anyhow::bail!("Unknown network NBT tag {}", tag),
    }
}

fn skip_network_nbt_root(r: &mut Reader<'_>) -> Result<()> {
    let tag = r.read_u8()?;
    if tag == 0 {
        return Ok(());
    }
    let nlen = r.read_var_u32()? as usize;
    r.skip(nlen)?;
    skip_network_nbt_payload(r, tag, 0)
}

pub fn decode_item_registry(body: &[u8]) -> std::collections::HashMap<i32, String> {
    let mut map = std::collections::HashMap::new();
    let mut r = Reader::new(body);
    let Ok(count) = r.read_var_u32() else { return map };
    for _ in 0..count.min(16_384) {
        let Ok(name) = r.read_string() else { break };
        let Ok(rid) = r.read_i16_le() else { break };
        let Ok(_comp) = r.read_bool() else { break };
        let Ok(_ver) = r.read_zigzag32() else { break };
        if skip_network_nbt_root(&mut r).is_err() {
            break;
        }
        let clean = name.strip_prefix("minecraft:").unwrap_or(&name).to_string();
        map.insert(rid as i32, clean);
    }
    map
}

#[derive(Debug, Clone, Default)]
pub struct DecodedItem {
    pub network_id: i32,
    pub count: i32,
    pub metadata: u32,
    pub stack_id: i32,
    pub block_runtime_id: u32,
    pub extra_raw: Vec<u8>,
    pub display_name: String,
    pub lore: Vec<String>,
    pub damage: i32,
}

#[derive(Default)]
struct LnbtMeta {
    display_name: String,
    lore: Vec<String>,
    damage: i32,
}

fn read_lnbt_str(r: &mut Reader<'_>) -> Result<String> {
    let len = r.read_u16_le()? as usize;
    let b = r.read_bytes(len)?;
    Ok(String::from_utf8_lossy(b).to_string())
}

fn walk_lnbt_payload(r: &mut Reader<'_>, tag: u8, key: &str, in_display: bool, out: &mut LnbtMeta, depth: u8) -> Result<()> {
    if depth > 24 {
        anyhow::bail!("lnbt depth");
    }
    match tag {
        0 => Ok(()),
        1 => r.skip(1),
        2 => r.skip(2),
        3 => {
            let v = r.read_i32_le()?;
            if key == "Damage" && out.damage == 0 {
                out.damage = v;
            }
            Ok(())
        }
        4 => r.skip(8),
        5 => r.skip(4),
        6 => r.skip(8),
        7 => {
            let n = r.read_i32_le()?.max(0) as usize;
            r.skip(n)
        }
        8 => {
            let s = read_lnbt_str(r)?;
            if in_display && key == "Name" {
                out.display_name = s;
            }
            Ok(())
        }
        9 => {
            let elem = r.read_u8()?;
            let n = r.read_i32_le()?.max(0) as usize;
            for _ in 0..n {
                if in_display && key == "Lore" && elem == 8 {
                    if let Ok(line) = read_lnbt_str(r) {
                        out.lore.push(line);
                    }
                } else {
                    walk_lnbt_payload(r, elem, "", in_display, out, depth + 1)?;
                }
            }
            Ok(())
        }
        10 => {
            let child_disp = in_display || key == "display";
            loop {
                let t = r.read_u8()?;
                if t == 0 {
                    break;
                }
                let k = read_lnbt_str(r)?;
                walk_lnbt_payload(r, t, &k, child_disp, out, depth + 1)?;
            }
            Ok(())
        }
        11 => {
            let n = r.read_i32_le()?.max(0) as usize;
            r.skip(n * 4)
        }
        12 => {
            let n = r.read_i32_le()?.max(0) as usize;
            r.skip(n * 8)
        }
        _ => anyhow::bail!("Unknown lnbt tag {}", tag),
    }
}

fn parse_item_extra_lnbt(extra: &[u8]) -> LnbtMeta {
    let mut out = LnbtMeta::default();
    if extra.len() < 4 {
        return out;
    }
    let mut r = Reader::new(extra);
    let Ok(has_nbt) = r.read_u16_le() else { return out };
    if has_nbt == 0xFFFF {
        let Ok(_ver) = r.read_u8() else { return out };
        let Ok(root_tag) = r.read_u8() else { return out };
        if root_tag == 10 {
            let _ = read_lnbt_str(&mut r);
            let _ = walk_lnbt_payload(&mut r, 10, "", false, &mut out, 0);
        }
    }
    out
}

pub fn decode_item_v4(r: &mut Reader<'_>) -> Result<DecodedItem> {
    let network_id = r.read_i16_le()? as i32;
    let count = r.read_u16_le()? as i32;
    let metadata = r.read_var_u32()?;
    let has_stack_id = r.read_bool()?;
    let stack_id = if has_stack_id { r.read_zigzag32()? } else { 0 };
    let block_runtime_id = r.read_var_u32()?;
    let extra = r.read_byte_array()?;
    let meta = if network_id != 0 && !extra.is_empty() {
        parse_item_extra_lnbt(extra)
    } else {
        LnbtMeta::default()
    };
    Ok(DecodedItem {
        network_id,
        count,
        metadata,
        stack_id,
        block_runtime_id,
        extra_raw: extra.to_vec(),
        display_name: meta.display_name,
        lore: meta.lore,
        damage: meta.damage,
    })
}

#[derive(Debug, Clone)]
pub struct DecodedLevelEvent {
    pub event: i32,
    pub pos: [f32; 3],
    pub data: i32,
}

pub fn decode_level_event(body: &[u8]) -> Result<DecodedLevelEvent> {
    let mut r = Reader::new(body);
    let event = r.read_zigzag32()?;
    let pos = r.read_vec3f()?;
    let data = r.read_zigzag32()?;
    Ok(DecodedLevelEvent { event, pos, data })
}

pub fn decode_inventory_content(body: &[u8]) -> Result<(i32, Vec<DecodedItem>)> {
    let mut r = Reader::new(body);
    let window_id = r.read_var_u32()? as i32;
    let count = r.read_var_u32()?.min(256);
    let mut items = Vec::with_capacity(count as usize);
    for _ in 0..count {
        items.push(decode_item_v4(&mut r)?);
    }
    Ok((window_id, items))
}

pub fn decode_inventory_slot(body: &[u8]) -> Result<(i32, u32, DecodedItem)> {
    let mut r = Reader::new(body);
    let window_id = r.read_var_u32()? as i32;
    let slot = r.read_var_u32()?;
    // Official Bedrock v975 / 1.26.60 InventorySlotPacket layout:
    // option<FullContainerName> + option<ItemV4 storage_item> + ItemV4 item
    if r.read_bool()? {
        let _cid = r.read_u8()?;
        if r.read_bool()? {
            r.skip(4)?; // dynamic_container_id
        }
    }
    if r.read_bool()? {
        let _storage_item = decode_item_v4(&mut r)?;
    }
    let item = decode_item_v4(&mut r)?;
    Ok((window_id, slot, item))
}

pub fn decode_update_attributes(body: &[u8]) -> Result<(u64, Vec<(String, f32, f32)>)> {
    let mut r = Reader::new(body);
    let rid = r.read_var_u64()?;
    let cnt = r.read_var_u32()?.min(64);
    let mut out = Vec::with_capacity(cnt as usize);
    for _ in 0..cnt {
        let _min = r.read_f32_le()?;
        let max = r.read_f32_le()?;
        let current = r.read_f32_le()?;
        let _dmin = r.read_f32_le()?;
        let _dmax = r.read_f32_le()?;
        let _def = r.read_f32_le()?;
        let name = r.read_string()?;
        let mod_cnt = r.read_var_u32()?.min(32);
        for _ in 0..mod_cnt {
            let _ = r.read_string()?;
            let _ = r.read_string()?;
            r.skip(13)?; // amount(f32)+op(i32)+operand(i32)+serializable(bool)
        }
        out.push((name, current, max));
    }
    Ok((rid, out))
}

#[derive(Debug)]
pub struct DecodedMoveDelta {
    pub runtime_id: u64,
    pub x: Option<f32>,
    pub y: Option<f32>,
    pub z: Option<f32>,
    pub yaw: Option<f32>,
}

pub fn decode_move_entity_delta(body: &[u8]) -> Result<DecodedMoveDelta> {
    let mut r = Reader::new(body);
    let runtime_id = r.read_var_u64()?;
    let x = if r.read_bool()? { Some(r.read_f32_le()?) } else { None };
    let y = if r.read_bool()? { Some(r.read_f32_le()?) } else { None };
    let z = if r.read_bool()? { Some(r.read_f32_le()?) } else { None };
    let _rx = if r.read_bool()? { Some(r.read_u8()?) } else { None };
    let ry = if r.read_bool()? { Some(r.read_u8()?) } else { None };
    let _rz = if r.read_bool()? { Some(r.read_u8()?) } else { None };
    let yaw = ry.map(|b| (b as f32) * (360.0 / 256.0));
    Ok(DecodedMoveDelta {
        runtime_id,
        x,
        y,
        z,
        yaw,
    })
}

#[derive(Debug, Clone)]
pub struct DecodedDisplayObjective {
    pub display_slot: String,
    pub objective_name: String,
    pub display_name: String,
    pub criteria_name: String,
    pub sort_order: i32,
}

#[derive(Debug, Clone)]
pub struct DecodedScoreEntry {
    pub entry_type: u32, // 0=remove, 1=player, 2=entity, 3=fake_player
    pub scoreboard_id: i64,
    pub objective_name: String,
    pub score: i32,
    pub custom_name: String,
    pub entity_unique_id: i64,
}

pub fn decode_remove_objective(body: &[u8]) -> Result<String> {
    let mut r = Reader::new(body);
    r.read_string()
}

pub fn decode_set_display_objective(body: &[u8]) -> Result<DecodedDisplayObjective> {
    let mut r = Reader::new(body);
    let display_slot = r.read_string()?;
    let objective_name = r.read_string()?;
    let display_name = r.read_string()?;
    let criteria_name = r.read_string()?;
    let sort_order = r.read_zigzag32()?;
    Ok(DecodedDisplayObjective {
        display_slot,
        objective_name,
        display_name,
        criteria_name,
        sort_order,
    })
}

/// Decode Bedrock 1.26.60+ (`v2168` and `v2168_hotfix4`) `set_score` (packet 108).
pub fn decode_set_score(body: &[u8]) -> Result<Vec<DecodedScoreEntry>> {
    decode_set_score_inner(body, false).or_else(|_| decode_set_score_inner(body, true))
}

fn decode_set_score_inner(body: &[u8], hotfix4_double_opt: bool) -> Result<Vec<DecodedScoreEntry>> {
    let mut r = Reader::new(body);
    let cnt = r.read_var_u32()?.min(256) as usize;
    let mut out = Vec::with_capacity(cnt);
    for _ in 0..cnt {
        let entry_type = r.read_var_u32()?;
        let _entry_type_name = r.read_string()?;
        let scoreboard_id = r.read_zigzag64()?;
        match entry_type {
            0 => {
                let objective_name = if hotfix4_double_opt {
                    if r.read_bool()? && r.read_bool()? {
                        r.read_string()?
                    } else {
                        String::new()
                    }
                } else if r.read_bool()? {
                    r.read_string()?
                } else {
                    String::new()
                };
                out.push(DecodedScoreEntry {
                    entry_type,
                    scoreboard_id,
                    objective_name,
                    score: 0,
                    custom_name: String::new(),
                    entity_unique_id: 0,
                });
            }
            3 => {
                let objective_name = r.read_string()?;
                let score = r.read_i32_le()?;
                let custom_name = r.read_string()?;
                out.push(DecodedScoreEntry {
                    entry_type,
                    scoreboard_id,
                    objective_name,
                    score,
                    custom_name,
                    entity_unique_id: 0,
                });
            }
            _ => {
                let objective_name = r.read_string()?;
                let score = r.read_i32_le()?;
                let entity_unique_id = r.read_zigzag64()?;
                out.push(DecodedScoreEntry {
                    entry_type,
                    scoreboard_id,
                    objective_name,
                    score,
                    custom_name: String::new(),
                    entity_unique_id,
                });
            }
        }
    }
    if r.remaining() != 0 {
        anyhow::bail!("trailing {} bytes in set_score", r.remaining());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sign_block_entity_data_roundtrip() {
        let lines = [
            "".to_string(),
            "§7^^^^^^^^^^^^^^^".to_string(),
            "§eEnter Search".to_string(),
            "§aDonutSMP".to_string(),
        ];
        let pkt = encode_sign_block_entity_data(12, 65, -34, &lines, true);
        // Strip leading packet ID varint (`56` = 1 byte)
        let mut r = Reader::new(&pkt);
        let pid = r.read_var_u32().unwrap();
        assert_eq!(pid, id::BLOCK_ENTITY_DATA);
        let body = r.read_bytes(r.remaining()).unwrap();
        let decoded = decode_sign_block_entity_data(body).unwrap().expect("sign decoded");
        assert_eq!(decoded.0, [12, 65, -34]);
        assert_eq!(decoded.1[0], "");
        assert_eq!(decoded.1[1], "^^^^^^^^^^^^^^^");
        assert_eq!(decoded.1[2], "Enter Search");
        assert_eq!(decoded.1[3], "DonutSMP");
    }

    #[test]
    fn scoreboard_packets_decode_cleanly() {
        // 1) SET_DISPLAY_OBJECTIVE
        let mut w = Writer::with_capacity(64);
        w.write_string("sidebar");
        w.write_string("donut_sb");
        w.write_string("§b§lDonutSMP");
        w.write_string("dummy");
        w.write_zigzag32(1); // descending
        let obj = decode_set_display_objective(w.as_slice()).unwrap();
        assert_eq!(obj.display_slot, "sidebar");
        assert_eq!(obj.objective_name, "donut_sb");
        assert_eq!(obj.display_name, "§b§lDonutSMP");
        assert_eq!(obj.sort_order, 1);

        // 2) SET_SCORE (fake_player + remove)
        let mut ws = Writer::with_capacity(128);
        ws.write_var_u32(2);
        // Entry 1: fake_player
        ws.write_var_u32(3);
        ws.write_string("fake_player");
        ws.write_zigzag64(10);
        ws.write_string("donut_sb");
        ws.write_i32_le(5);
        ws.write_string("§aMoney: §f$3M");
        // Entry 2: remove
        ws.write_var_u32(0);
        ws.write_string("remove");
        ws.write_zigzag64(11);
        ws.write_bool(true);
        ws.write_string("donut_sb");
        let entries = decode_set_score(ws.as_slice()).unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].entry_type, 3);
        assert_eq!(entries[0].score, 5);
        assert_eq!(entries[0].custom_name, "§aMoney: §f$3M");
        assert_eq!(entries[1].entry_type, 0);
        assert_eq!(entries[1].scoreboard_id, 11);

        // 3) REMOVE_OBJECTIVE
        let mut wr = Writer::with_capacity(16);
        wr.write_string("donut_sb");
        assert_eq!(decode_remove_objective(wr.as_slice()).unwrap(), "donut_sb");
    }
}
