use libp2p::{gossipsub::IdentTopic, Swarm};
use serde::{Deserialize, Serialize};

use crate::behaviour::ChatBehaviour;

/// Represents a chatroom
pub struct ChatRoom {
    pub name: String,
    pub topic: IdentTopic,
    pub messages: Vec<ChatMessage>,
}

impl ChatRoom {
    /// Creates a new chatroom
    pub fn new(name: &str) -> Self {
        Self {
            name: name.to_string(),
            topic: IdentTopic::new(name),
            messages: Vec::new(),
        }
    }

    /// Pushes a new message locally to the chatroom
    pub fn print_message(&mut self, msg: ChatMessage) {
        self.messages.push(msg);
    }

    /// Logs a system message
    pub fn log(&mut self, msg: String) {
        self.messages.push(ChatMessage {
            username: "SYSTEM".into(),
            content: msg,
        });
    }

    /// Prints a message to the users chatroom and sends the message out for other
    /// users to recieve
    pub fn send_message(&mut self, msg: ChatMessage, swarm: &mut Swarm<ChatBehaviour>) {
        self.print_message(msg.clone());

        // Send message to other users
        match serde_cbor::to_vec(&msg) {
            Ok(encoded) => {
                if let Err(err) = swarm
                    .behaviour_mut()
                    .gossipsub
                    .publish(self.topic.clone(), encoded)
                {
                    self.log(format!("PUBLISH ERROR: {}", err));
                }
            }
            Err(err) => {
                self.log(format!("CBOR ENCODE ERROR: {}", err));
            }
        }
    }
}

/// Represents a chat message
#[derive(Debug, Serialize, Deserialize, Clone, Eq, PartialEq)]
pub struct ChatMessage {
    pub username: String,
    pub content: String,
}
