use libp2p::{request_response, swarm::NetworkBehaviour};
use serde::{Deserialize, Serialize};

/// Represents a file request
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileRequest(pub String);

/// Represents a file response
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileResponse(pub Vec<u8>);


#[derive(NetworkBehaviour)]
pub struct ReqResBehaviour {
    request_response: request_response::cbor::Behaviour<FileRequest, FileResponse>,
}
