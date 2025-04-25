use libp2p::{
    gossipsub,
    kad::{self, store::MemoryStore},
    mdns, request_response,
    swarm::NetworkBehaviour,
};
use serde::{Deserialize, Serialize};

use crate::chat::ChatMessage;

/// The network behaviours required for the app
#[derive(NetworkBehaviour)]
pub struct ChatBehaviour {
    pub mdns: mdns::tokio::Behaviour,
    pub gossipsub: gossipsub::Behaviour,
    pub kademlia: kad::Behaviour<MemoryStore>,
    pub file_request_response: request_response::cbor::Behaviour<FileRequest, FileResponse>,
    pub direct_message: request_response::cbor::Behaviour<DMRequest, ()>,
}

/// Represents a file request
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileRequest(pub String);

/// Represents a file response
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileResponse(pub Vec<u8>);

// Represents a direct message
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DMRequest(pub ChatMessage);
