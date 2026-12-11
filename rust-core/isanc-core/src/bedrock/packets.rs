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
    pub const MOVE_PLAYER: u32 = 19;
    pub const UPDATE_BLOCK: u32 = 21;
    pub const UPDATE_ATTRIBUTES: u32 = 29;
    pub const MOB_EQUIPMENT: u32 = 31;
    pub const SET_ENTITY_MOTION: u32 = 40;
    pub const SET_HEALTH: u32 = 42;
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
    pub const MOVE_ENTITY_DELTA: u32 = 111;
    pub const SET_LOCAL_PLAYER_INITIALIZED: u32 = 113;
    pub const NETWORK_STACK_LATENCY: u32 = 115;
    pub const CLIENT_CACHE_STATUS: u32 = 129;
    pub const NETWORK_SETTINGS: u32 = 143;
    pub const PLAYER_AUTH_INPUT: u32 = 144;
    pub const ITEM_STACK_REQUEST: u32 = 147;
    pub const ITEM_STACK_RESPONSE: u32 = 148;
    pub const CORRECT_PLAYER_MOVE_PREDICTION: u32 = 161;
    pub const ITEM_REGISTRY: u32 = 162;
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

/// 20Hz `player_auth_input` packet (1.26.60 wire format) for GrimAC-clean physics & movement.
pub fn encode_player_auth_input(
    pitch: f32,
    yaw: f32,
    position: [f32; 3],
    move_vec: [f32; 2],
    delta: [f32; 3],
    tick: u64,
    jumping: bool,
    sneaking: bool,
    vertical_collision: bool,
) -> Vec<u8> {
    let mut w = Writer::with_capacity(128);
    w.write_f32_le(pitch);
    w.write_f32_le(yaw);
    w.write_vec3f(position);
    w.write_vec2f(move_vec);
    w.write_f32_le(yaw); // head_yaw

    // input_data bitset encoded as varint array in 1.26.60
    let mut flags = Vec::new();
    if move_vec[1] > 0.1 { flags.push(1u32); } // up
    if move_vec[1] < -0.1 { flags.push(2u32); } // down
    if move_vec[0] < -0.1 { flags.push(3u32); } // left
    if move_vec[0] > 0.1 { flags.push(4u32); } // right
    if jumping { flags.push(6u32); flags.push(13u32); } // jumping + start_jumping
    if sneaking { flags.push(5u32); flags.push(11u32); } // sneaking
    if vertical_collision { flags.push(60u32); } // vertical_collision
    w.write_var_u32(flags.len() as u32);
    for f in flags { w.write_var_u32(f); }

    w.write_var_u32(1); // input_mode = mouse
    w.write_var_u32(0); // play_mode = normal
    w.write_zigzag32(1); // interaction_model = crosshair
    w.write_vec2f([pitch, yaw]); // interact_rotation
    w.write_var_u64(tick);
    w.write_vec3f(delta);
    w.write_bool(false); // transaction = None
    w.write_bool(false); // item_stack_request = None
    w.write_bool(false); // block_action = None
    w.write_bool(false); // vehicle_rotation = None
    w.write_bool(false); // predicted_vehicle = None
    w.write_vec2f(move_vec); // analogue_move_vector
    let yaw_rad = yaw.to_radians();
    let pitch_rad = pitch.to_radians();
    let cp = pitch_rad.cos();
    w.write_vec3f([-yaw_rad.sin() * cp, -pitch_rad.sin(), yaw_rad.cos() * cp]); // camera_orientation
    w.write_vec2f(move_vec); // raw_move_vector
    wrap_packet(id::PLAYER_AUTH_INPUT, w.as_slice())
}

/// Encode `item_stack_request` for swap or take between any of:
/// `container_id`: 12=hotbar_and_inventory, 6=armor, 34=offhand, 7=container, 30=shulker, 59=cursor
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
    let mut w = Writer::with_capacity(64);
    w.write_var_u32(1); // 1 request
    w.write_zigzag32(request_id);
    w.write_var_u32(1); // 1 action
    if is_swap {
        w.write_u8(2); // type_id = swap
    } else {
        w.write_u8(0); // type_id = take
        w.write_u8(count.max(1));
    }
    // source FullContainerName + slot + stack_id
    w.write_u8(src_container_id);
    w.write_bool(false); // dynamic_container_id = None
    w.write_u8(src_slot);
    w.write_zigzag32(src_stack_id);
    // destination FullContainerName + slot + stack_id
    w.write_u8(dst_container_id);
    w.write_bool(false);
    w.write_u8(dst_slot);
    w.write_zigzag32(dst_stack_id);
    w.write_var_u32(0); // custom_names
    w.write_i32_le(0); // cause
    wrap_packet(id::ITEM_STACK_REQUEST, w.as_slice())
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
    Ok(DecodedStartGame {
        entity_id,
        runtime_entity_id,
        position,
        pitch: rot[0],
        yaw: rot[1],
        dimension,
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
