use crate::file_sharing::{FileResponse, FileRequest};
use libp2p::{
    gossipsub,
    kad::{self, store::MemoryStore},
    mdns,
    request_response,
    swarm::NetworkBehaviour,
};

/// The network behaviours required for the app
#[derive(NetworkBehaviour)]
pub struct ChatBehaviour {
    pub mdns: mdns::tokio::Behaviour,
    pub gossipsub: gossipsub::Behaviour,
    pub kademlia: kad::Behaviour<MemoryStore>,
    pub request_response: request_response::cbor::Behaviour<FileRequest, FileResponse>,
}
