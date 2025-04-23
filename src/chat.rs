use libp2p::{gossipsub::IdentTopic, Swarm};
use serde::{Deserialize, Serialize};

use crate::behaviour::ChatBehaviour;

pub struct ChatRoom {
    pub name: String,
    pub topic: IdentTopic,
    pub messages: Vec<String>,
}

impl ChatRoom {
    pub fn new(name: &str) -> Self {
        Self {
            name: name.to_string(),
            topic: IdentTopic::new(name),
            messages: Vec::new(),
        }
    }

    pub fn print_message(&mut self, msg: String) {
        self.messages.push(msg);
    }

    pub fn send_message(&mut self, msg: ChatMessage, swarm: &mut Swarm<ChatBehaviour>) {
        self.print_message(format!("{}: {}", msg.username, msg.content));

        // Send message to other users
        match serde_cbor::to_vec(&msg) {
            Ok(encoded) => {
                if let Err(err) = swarm
                    .behaviour_mut()
                    .gossipsub
                    .publish(self.topic.clone(), encoded)
                {
                    self.messages.push(format!("PUBLISH ERROR: {}", err));
                }
            }
            Err(err) => {
                self.messages.push(format!("CBOR ENCODE ERROR: {}", err));
            }
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub struct ChatMessage {
    pub username: String,
    pub content: String,
}
