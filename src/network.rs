use std::time::Duration;

use crate::behaviour::ChatBehaviour;
use crate::chat::ChatMessage;
use crate::App;
use color_eyre::Result;
use crossterm::event::{Event, KeyEventKind};
use futures::{FutureExt, StreamExt};
use libp2p::{gossipsub, mdns, noise, swarm::SwarmEvent, tcp, yamux, Swarm, SwarmBuilder};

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
            Ok(ChatBehaviour {
                mdns: mdns::tokio::Behaviour::new(
                    mdns::Config::default(),
                    key.public().to_peer_id(),
                )?,
                gossipsub: gossipsub::Behaviour::new(
                    gossipsub::MessageAuthenticity::Signed(key.clone()),
                    gossipsub::Config::default(),
                )?,
            })
        })?
        .with_swarm_config(|cfg| cfg.with_idle_connection_timeout(Duration::from_secs(60)))
        .build();

    swarm.behaviour_mut().gossipsub.subscribe(topic)?;
    swarm.listen_on("/ip4/0.0.0.0/tcp/0".parse()?)?;
    swarm.listen_on("/ip4/0.0.0.0/udp/0/quic-v1".parse()?)?;

    Ok(swarm)
}

pub async fn handle_events(app: &mut App, swarm: &mut Swarm<ChatBehaviour>) -> Result<()> {
    let from_event_stream = app.event_stream.next().fuse();

    tokio::select! {
        event = from_event_stream => {
            if let Some(Ok(Event::Key(key))) = event {
                if key.kind == KeyEventKind::Press {
                    app.on_key_event(key, swarm);
                }
            }
        }

        swarm_event = swarm.select_next_some() => {
            match swarm_event {
                SwarmEvent::NewListenAddr { address, .. } => {
                    app.current_room_mut().print_message(format!("Your node is listening on {address}"));
                }

                SwarmEvent::Behaviour(crate::behaviour::ChatBehaviourEvent::Mdns(mdns::Event::Discovered(list))) => {
                    for (peer_id, addr) in list {
                        app.current_room_mut().print_message(format!("Discovered peer {peer_id} at {addr}"));
                        swarm.behaviour_mut().gossipsub.add_explicit_peer(&peer_id);
                    }
                }

                SwarmEvent::Behaviour(crate::behaviour::ChatBehaviourEvent::Mdns(mdns::Event::Expired(list))) => {
                    for (peer_id, addr) in list {
                        app.current_room_mut().print_message(format!("Expired peer {peer_id} at {addr}"));
                        swarm.behaviour_mut().gossipsub.remove_explicit_peer(&peer_id);
                    }
                }

                SwarmEvent::Behaviour(crate::behaviour::ChatBehaviourEvent::Gossipsub(
                    gossipsub::Event::Message { message, .. },
                )) => {
                match serde_cbor::from_slice::<ChatMessage>(&message.data) {
                        Ok(chat_msg) => {
                            app.current_room_mut().print_message(format!("{}: {}", chat_msg.username, chat_msg.content));
                        }
                        Err(err) => {
                            app.current_room_mut().print_message(format!("CBOR DECODE ERROR: {err}"));
                        }
                    }
                }

                _ => {}
            }
        }

        _ = tokio::time::sleep(tokio::time::Duration::from_millis(100)) => {}
    }

    Ok(())
}
