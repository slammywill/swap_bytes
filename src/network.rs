use crate::behaviour::{DMRequest, FileRequest, FileResponse};
use crate::chat::ChatMessage;
use crate::App;
use crate::{behaviour::ChatBehaviour, chat::ChatRoom};
use color_eyre::Result;
use crossterm::event::{Event, KeyEventKind};
use futures::{FutureExt, StreamExt};
use libp2p::gossipsub::Message;
use libp2p::kad::{Record, RecordKey};
use libp2p::request_response::ProtocolSupport;
use libp2p::{
    gossipsub,
    kad::{self, store::MemoryStore, Mode},
    mdns, noise,
    swarm::SwarmEvent,
    tcp, yamux, Swarm, SwarmBuilder,
};
use libp2p::{request_response, Multiaddr, PeerId, StreamProtocol};
use std::time::Duration;
use tokio::fs::File;
use tokio::io::AsyncWriteExt;

const BOOTSTRAP_ADDR: &str = "";
const BOOTSTRAP_PEER_ID: &str = "";

/// Sets up the swarm using all needed behaviours and starts listening
pub fn build_swarm(topic: &gossipsub::IdentTopic) -> Result<Swarm<ChatBehaviour>> {
    let mut swarm = SwarmBuilder::with_new_identity()
        .with_tokio()
        .with_tcp(
            tcp::Config::default(),
            noise::Config::new,
            yamux::Config::default,
        )?
        .with_quic()
        .with_behaviour(|key| {
            let peer_id = key.public().to_peer_id();
            Ok(ChatBehaviour {
                mdns: mdns::tokio::Behaviour::new(mdns::Config::default(), peer_id)?,
                gossipsub: gossipsub::Behaviour::new(
                    gossipsub::MessageAuthenticity::Signed(key.clone()),
                    gossipsub::Config::default(),
                )?,
                kademlia: kad::Behaviour::new(peer_id, MemoryStore::new(peer_id)),
                file_request_response: request_response::cbor::Behaviour::new(
                    [(StreamProtocol::new("/file-exchange"), ProtocolSupport::Full)],
                    request_response::Config::default(),
                ),
                direct_message: request_response::cbor::Behaviour::new(
                    [(StreamProtocol::new("/dm"), ProtocolSupport::Full)],
                    request_response::Config::default(),
                ),
            })
        })?
        .with_swarm_config(|cfg| cfg.with_idle_connection_timeout(Duration::from_secs(60)))
        .build();

    swarm.behaviour_mut().gossipsub.subscribe(topic)?;
    swarm.behaviour_mut().kademlia.set_mode(Some(Mode::Server));

    // Add bootstrap node if a valid one is given, otherwise ignore
    if let (Ok(bootstrap_addr), Ok(bootstrap_peer_id)) = (
        BOOTSTRAP_ADDR.parse::<Multiaddr>(),
        BOOTSTRAP_PEER_ID.parse::<PeerId>(),
    ) {
        swarm
            .behaviour_mut()
            .kademlia
            .add_address(&bootstrap_peer_id, bootstrap_addr);
    }

    swarm.listen_on("/ip4/0.0.0.0/tcp/0".parse()?)?;
    swarm.listen_on("/ip4/0.0.0.0/udp/0/quic-v1".parse()?)?;

    Ok(swarm)
}

/// Handle MDNS discovered event
pub fn handle_mdns_discovered(
    app: &mut App,
    list: Vec<(PeerId, Multiaddr)>,
    swarm: &mut Swarm<ChatBehaviour>,
) {
    for (peer_id, addr) in list {
        app.current_room_mut()
            .log(format!("Discovered peer {peer_id} at {addr}"));
        swarm.behaviour_mut().gossipsub.add_explicit_peer(&peer_id);
        swarm.behaviour_mut().kademlia.add_address(&peer_id, addr);
    }
}

/// Handle MDNS expired event
pub fn handle_mdns_expired(
    app: &mut App,
    list: Vec<(PeerId, Multiaddr)>,
    swarm: &mut Swarm<ChatBehaviour>,
) {
    for (peer_id, addr) in list {
        app.current_room_mut()
            .log(format!("Expired peer {peer_id} at {addr}"));
        swarm
            .behaviour_mut()
            .gossipsub
            .remove_explicit_peer(&peer_id);
    }
}

/// Handle gossipsub message event
pub fn handle_gossipsub_message(app: &mut App, message: Message) {
    let topic = &message.topic;
    if let Some(room) = app.chatrooms.iter_mut().find(|r| &r.topic.hash() == topic) {
        match serde_cbor::from_slice::<ChatMessage>(&message.data) {
            Ok(chat_msg) => {
                room.print_message(ChatMessage {
                    username: chat_msg.username,
                    content: chat_msg.content,
                });
            }
            Err(err) => {
                room.log(format!("CBOR DECODE ERROR: {err}"));
            }
        }
    }
}

/// Handle Kademlia DHT query progressed event
pub fn handle_kad_query_progressed(
    app: &mut App,
    swarm: &mut Swarm<ChatBehaviour>,
    result: kad::QueryResult,
) {
    match result {
        kad::QueryResult::GetRecord(Ok(kad::GetRecordOk::FoundRecord(kad::PeerRecord {
            record: kad::Record { key, value, .. },
            ..
        }))) => {
            let key_str = std::str::from_utf8(key.as_ref()).unwrap();
            match key_str {
                // Record is for a chatroom
                k if k.starts_with("chatroom:") => {
                    handle_kad_chatroom_entry_found(app, swarm, value);
                }
                // Record is for a username:peer_id
                k if k.starts_with("username:") => {
                    handle_kad_username_entry_found(app, swarm, value, key_str);
                }
                _ => {}
            }
        }

        // Kademlia DHT record not found event
        kad::QueryResult::GetRecord(Err(kad::GetRecordError::NotFound { key, .. })) => {
            let key_str = std::str::from_utf8(key.as_ref()).unwrap_or("");
            handle_kad_entry_not_found(app, swarm, key_str);
        }

        // Kademlia DHT get record error
        kad::QueryResult::GetRecord(Err(e)) => {
            app.current_room_mut().log(format!("DHT query error: {e}"));
        }

        _ => {}
    }
}

/// Handle Kademlia DHT chatroom entry found
pub fn handle_kad_chatroom_entry_found(
    app: &mut App,
    swarm: &mut Swarm<ChatBehaviour>,
    value: Vec<u8>,
) {
    match serde_cbor::from_slice::<String>(&value) {
        Ok(room_name) => {
            // If trying to create a room that exists, tell user
            if app.pending_new_chatroom.is_some() {
                app.current_room_mut().log(format!(
                                                "Room \"{room_name}\" already exists. Use \"/join {room_name}\" to switch to it."
                                            ));
                app.pending_new_chatroom = None;

                // Join chatroom on /join command
            } else {
                // Only change once as each query result will trigger this section
                if let Some(index) = app.chatrooms.iter().position(|r| r.name == room_name) {
                    if app.current_room_index != index {
                        app.current_room_index = index;
                        app.current_room_mut()
                            .log(format!("Joined chatroom \"{}\"", room_name));
                    }
                } else {
                    let new_room = ChatRoom::new(&room_name);
                    swarm
                        .behaviour_mut()
                        .gossipsub
                        .subscribe(&new_room.topic)
                        .ok();
                    app.chatrooms.push(new_room);
                    app.current_room_index = app.chatrooms.len() - 1;
                    app.current_room_mut()
                        .log(format!("Joined chatroom \"{}\"", room_name));
                }
            }
        }
        Err(err) => {
            app.current_room_mut()
                .log(format!("DHT DECODE ERROR: {err}"));
        }
    }
}

/// Handle Kademlia DHT username entry found
pub fn handle_kad_username_entry_found(
    app: &mut App,
    swarm: &mut Swarm<ChatBehaviour>,
    value: Vec<u8>,
    key_str: &str,
) {
    match serde_cbor::from_slice::<Vec<u8>>(&value) {
        Ok(peer_id_bytes) => match PeerId::from_bytes(&peer_id_bytes) {
            Ok(peer_id) => {
                // Send file request
                if let Some((target_username, filename)) = &app.pending_file_request.clone() {
                    let expected_key = format!("username:{target_username}");
                    if expected_key == key_str && !app.file_request_sent {
                        swarm
                            .behaviour_mut()
                            .file_request_response
                            .send_request(&peer_id, FileRequest(filename.to_string()));
                        app.current_room_mut().log(format!(
                            "File request for \"{filename}\" sent to {target_username} ({peer_id})"
                        ));
                        app.file_request_sent = true;
                    }
                }

                // Send direct message
                if let Some((target_username, message)) = &app.pending_dm.clone() {
                    let expected_key = format!("username:{target_username}");
                    if expected_key == key_str {
                        swarm
                            .behaviour_mut()
                            .direct_message
                            .send_request(&peer_id, DMRequest(message.clone()));
                        app.pending_dm = None;
                    }
                }
            }
            Err(err) => {
                app.current_room_mut()
                    .log(format!("Invalid PeerId in DHT: {err}"));
            }
        },
        Err(err) => {
            app.current_room_mut()
                .log(format!("DHT DECODE ERROR: {err}"));
        }
    }
}

/// Handle Kademlia DHT query result not found
pub fn handle_kad_entry_not_found(app: &mut App, swarm: &mut Swarm<ChatBehaviour>, key_str: &str) {
    // Check record is about a chatroom
    if let Some(room_name) = key_str.strip_prefix("chatroom:") {
        // Create new chatroom
        if app.pending_new_chatroom.as_deref() == Some(room_name) {
            let new_room = ChatRoom::new(room_name);
            swarm
                .behaviour_mut()
                .gossipsub
                .subscribe(&new_room.topic)
                .ok();

            app.chatrooms.push(new_room);

            let key = RecordKey::new(&format!("chatroom:{}", room_name));
            let value = serde_cbor::to_vec(&room_name).unwrap_or_default();
            let record = Record {
                key,
                value,
                publisher: None,
                expires: None,
            };

            if let Err(e) = swarm
                .behaviour_mut()
                .kademlia
                .put_record(record, libp2p::kad::Quorum::One)
            {
                app.current_room_mut()
                    .log(format!("Failed to publish room to DHT: {e}"));
            } else {
                app.current_room_mut().log("Room published to DHT!".into());
            }
            app.pending_new_chatroom = None;

            // Join chatroom error
        } else {
            app.current_room_mut()
                .log(format!("Room \"{room_name}\" not found in DHT."));
        }
    }
    // Check if record is for a username
    else if let Some(username) = key_str.strip_prefix("username:") {
        app.current_room_mut()
            .log(format!("No user found with username {username}"));
    }
}

/// Handle file request event
pub async fn handle_file_request(
    app: &mut App,
    request: FileRequest,
    channel: request_response::ResponseChannel<FileResponse>,
) -> Result<()> {
    let filename = request.0;
    app.current_room_mut()
        .log(format!("File request recieved for file \"{}\"", filename));
    app.current_room_mut()
        .log("To accept and send the file use: \"/send\"".into());
    app.file_requested = Some((filename, channel));
    Ok(())
}

/// Handle file response event
pub async fn handle_file_response(app: &mut App, response: FileResponse) -> Result<()> {
    let FileResponse(file_bytes) = response;
    if let Some((_, filename)) = &app.pending_file_request.take() {
        let save_path = format!("downloads/{}", filename);
        if let Err(e) = tokio::fs::create_dir_all("downloads").await {
            app.current_room_mut()
                .log(format!("Failed to create downloads directory: {}", e));
            return Ok(());
        }

        if file_bytes.is_empty() {
            app.current_room_mut().log(format!(
                "File response is empty. The file \"{}\" likely does not exist",
                filename.clone()
            ));
            return Ok(());
        }

        match File::create(&save_path).await {
            Ok(mut file) => {
                if let Err(e) = file.write_all(&file_bytes).await {
                    app.current_room_mut()
                        .log(format!("Failed to write file: {e}"));
                } else {
                    app.current_room_mut()
                        .log(format!("File saved to {save_path}"));
                }
            }
            Err(e) => {
                app.current_room_mut()
                    .log(format!("Failed to create file: {e}"));
            }
        }
    }
    Ok(())
}

/// Handles all of the network events
pub async fn handle_events(app: &mut App, swarm: &mut Swarm<ChatBehaviour>) -> Result<()> {
    let from_event_stream = app.event_stream.next().fuse();

    tokio::select! {

    // Keypress event
    event = from_event_stream => {
        if let Some(Ok(Event::Key(key))) = event {
            if key.kind == KeyEventKind::Press {
                app.on_key_event(key, swarm).await;
            }
        }
    }

        swarm_event = swarm.select_next_some() => {
            match swarm_event {
                SwarmEvent::NewListenAddr { address, .. } => {
                    app.current_room_mut().log(format!("Your node is listening on {address}"));
                }
                SwarmEvent::Behaviour(crate::behaviour::ChatBehaviourEvent::Mdns(mdns::Event::Discovered(list))) => {
                    handle_mdns_discovered(app, list, swarm);
                }
                SwarmEvent::Behaviour(crate::behaviour::ChatBehaviourEvent::Mdns(mdns::Event::Expired(list))) => {
                    handle_mdns_expired(app, list, swarm);
                }
                SwarmEvent::Behaviour(crate::behaviour::ChatBehaviourEvent::Gossipsub(
                    gossipsub::Event::Message { message, .. },
                )) => {
                    handle_gossipsub_message(app, message);
                }

                // Kademlia DHT query progress event
                SwarmEvent::Behaviour(crate::behaviour::ChatBehaviourEvent::Kademlia(
                    kad::Event::OutboundQueryProgressed { result, .. },
                )) => {
                    handle_kad_query_progressed(app, swarm, result);
                }

                SwarmEvent::Behaviour(crate::behaviour::ChatBehaviourEvent::FileRequestResponse(
                    request_response::Event::Message { message, .. },
                )) => match message {
                    // Recieved message request
                    request_response::Message::Request {
                        request, channel, ..
                    } => {
                        let _ = handle_file_request(app, request, channel).await;
                    }
                    // Recieved message response
                    request_response::Message::Response {
                        response, ..
                    } => {
                        let _ = handle_file_response(app, response).await;
                    }
                }

                SwarmEvent::Behaviour(crate::behaviour::ChatBehaviourEvent::DirectMessage(
                    request_response::Event::Message { message, .. },
                )) => match message {
                    request_response::Message::Request {
                        request, ..
                    } => {
                        let ChatMessage { username, content } = request.0;
                        app.current_room_mut().print_message(ChatMessage { username, content: format!("DM: {content}") });
                    }
                    // DM does not use response
                    request_response::Message::Response {
                        ..
                    } => {}
                }
                _ => {}
            }
        }

            _ = tokio::time::sleep(tokio::time::Duration::from_millis(100)) => {}
    }

    Ok(())
}
