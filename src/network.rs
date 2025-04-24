use std::time::Duration;

use crate::chat::ChatMessage;
use crate::App;
use crate::{behaviour::ChatBehaviour, chat::ChatRoom};
use color_eyre::Result;
use crossterm::event::{Event, KeyEventKind};
use futures::{FutureExt, StreamExt};
use libp2p::request_response::ProtocolSupport;
use libp2p::{
    gossipsub,
    kad::{self, store::MemoryStore, Mode},
    mdns, noise,
    swarm::SwarmEvent,
    tcp, yamux, Swarm, SwarmBuilder,
};
use libp2p::{request_response, StreamProtocol};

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
                request_response: request_response::cbor::Behaviour::new(
                    [(
                        StreamProtocol::new("/file-exchange/1"),
                        ProtocolSupport::Full,
                    )],
                    request_response::Config::default(),
                ),
            })
        })?
        .with_swarm_config(|cfg| cfg.with_idle_connection_timeout(Duration::from_secs(60)))
        .build();

    swarm.behaviour_mut().gossipsub.subscribe(topic)?;
    swarm.behaviour_mut().kademlia.set_mode(Some(Mode::Server));
    swarm.listen_on("/ip4/0.0.0.0/tcp/0".parse()?)?;
    swarm.listen_on("/ip4/0.0.0.0/udp/0/quic-v1".parse()?)?;

    Ok(swarm)
}

/// Handles all of the network events
pub async fn handle_events(app: &mut App, swarm: &mut Swarm<ChatBehaviour>) -> Result<()> {
    let from_event_stream = app.event_stream.next().fuse();

    tokio::select! {

        // Keypress event
        event = from_event_stream => {
            if let Some(Ok(Event::Key(key))) = event {
                if key.kind == KeyEventKind::Press {
                    app.on_key_event(key, swarm);
                }
            }
        }

        swarm_event = swarm.select_next_some() => {
            match swarm_event {
                // Start listening event
                SwarmEvent::NewListenAddr { address, .. } => {
                    app.current_room_mut().log(format!("Your node is listening on {address}"));
                }

                // Discover peer event
                SwarmEvent::Behaviour(crate::behaviour::ChatBehaviourEvent::Mdns(mdns::Event::Discovered(list))) => {
                    for (peer_id, addr) in list {
                        app.current_room_mut().log(format!("Discovered peer {peer_id} at {addr}"));
                        swarm.behaviour_mut().gossipsub.add_explicit_peer(&peer_id);
                        swarm.behaviour_mut().kademlia.add_address(&peer_id, addr);
                    }
                }

                // Peer expired event
                SwarmEvent::Behaviour(crate::behaviour::ChatBehaviourEvent::Mdns(mdns::Event::Expired(list))) => {
                    for (peer_id, addr) in list {
                        app.current_room_mut().log(format!("Expired peer {peer_id} at {addr}"));
                        swarm.behaviour_mut().gossipsub.remove_explicit_peer(&peer_id);
                    }
                }

                // Message recieved event
                SwarmEvent::Behaviour(crate::behaviour::ChatBehaviourEvent::Gossipsub(
                    gossipsub::Event::Message { message, .. },
                )) => {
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

                // Kademlia DHT query progress event
                SwarmEvent::Behaviour(crate::behaviour::ChatBehaviourEvent::Kademlia(
                    kad::Event::OutboundQueryProgressed { result, .. },
                )) => {
                    match result {
                        kad::QueryResult::GetRecord(Ok(
                            kad::GetRecordOk::FoundRecord(kad::PeerRecord {
                                record: kad::Record { key, value, .. },
                                ..
                            }),
                        )) => {
                            let key_str = std::str::from_utf8(key.as_ref()).unwrap();

                            match key_str {
                                k if k.starts_with("chatroom:") => {
                                    match serde_cbor::from_slice::<String>(&value) {
                                        Ok(room_name) => {
                                            // Only change once as each query result will trigger this section
                                            if let Some(index) = app.chatrooms.iter().position(|r| r.name == room_name) {
                                                if app.current_room_index != index {
                                                    app.current_room_index = index;
                                                    app.current_room_mut().log(format!("Joined chatroom \"{}\"", room_name));
                                                }
                                            } else {
                                                let new_room = ChatRoom::new(&room_name);
                                                swarm.behaviour_mut().gossipsub.subscribe(&new_room.topic).ok();
                                                app.chatrooms.push(new_room);
                                                app.current_room_index = app.chatrooms.len() - 1;
                                                app.current_room_mut().log(format!("Joined chatroom \"{}\"", room_name));
                                            }
                                        }
                                        Err(err) => {
                                            app.current_room_mut().log(format!("DHT DECODE ERROR: {err}"));
                                        }
                                    }
                                }
                                k if k.starts_with("id:") => {
                                    match serde_cbor::from_slice::<String>(&value) {
                                        Ok(id) => {
                                        }
                                        Err(err) => {
                                            app.current_room_mut().log(format!("DHT DECODE ERROR: {err}"));
                                        }
                                    }
                                }
                                _ => {}
                            }

                        }

                        // Kademlia DHT record not found event
                        kad::QueryResult::GetRecord(Err(kad::GetRecordError::NotFound { key, .. })) => {
                            app.current_room_mut().log(format!(
                                "Room {:?} not found in DHT.",
                                std::str::from_utf8(key.as_ref()).unwrap()
                            ));
                        }

                        // Kademlia DHT get record error
                        kad::QueryResult::GetRecord(Err(e)) => {
                            app.current_room_mut().log(format!("DHT query error: {e}"));
                        }

                        _ => {}
                    }
                }

                _ => {}
            }
        }

        _ = tokio::time::sleep(tokio::time::Duration::from_millis(100)) => {}
    }

    Ok(())
}
