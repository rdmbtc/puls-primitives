// SPDX-License-Identifier: MIT
pragma solidity ^0.8.24;

/**
 * @title PulsWalrusRegistry
 * @notice Lightweight on-chain proof registry on Arc Testnet (Chain ID 5042002)
 *         anchoring cryptographic SHA-256 digests of AI trade receipts and market
 *         resolutions stored on Walrus via Morse CLI.
 *
 *         Keeps all USDC (0x3600000000000000000000000000000000000000, 6 decimals)
 *         market & betting contracts untouched while providing verifiable
 *         tamper-evident provenance for every autonomous agent action.
 */
contract PulsWalrusRegistry {
    uint8 public constant PROOF_TYPE_AI_TRADE_RECEIPT = 1;
    uint8 public constant PROOF_TYPE_MARKET_RESOLUTION = 2;

    struct ProofAnchor {
        bytes32 sha256Hash;
        string morseEntryId;
        string walrusBlobId;
        uint8 proofType; // 1 = AI_TRADE_RECEIPT, 2 = MARKET_RESOLUTION
        uint64 timestamp;
    }

    address public owner;
    mapping(address => bool) public relayers;

    /// @dev marketId => ordered list of anchored proofs.
    mapping(uint256 => ProofAnchor[]) private _marketProofs;

    /// @dev marketId => sha256Hash => anchored flag (prevents duplicate anchors).
    mapping(uint256 => mapping(bytes32 => bool)) public isAnchored;

    /// @dev total proofs anchored across all markets.
    uint256 public totalProofs;

    event ProofAnchored(
        uint256 indexed marketId,
        bytes32 indexed sha256Hash,
        string morseEntryId,
        string walrusBlobId,
        uint8 proofType,
        uint64 timestamp,
        address indexed relayer
    );

    event RelayerUpdated(address indexed relayer, bool allowed);
    event OwnershipTransferred(address indexed previousOwner, address indexed newOwner);

    error NotOwner();
    error NotRelayer();
    error ZeroAddress();
    error InvalidHash();
    error InvalidProofType();
    error EmptyMorseEntryId();
    error EmptyWalrusBlobId();
    error AlreadyAnchored();

    modifier onlyOwner() {
        if (msg.sender != owner) revert NotOwner();
        _;
    }

    modifier onlyRelayer() {
        if (!relayers[msg.sender]) revert NotRelayer();
        _;
    }

    constructor() {
        owner = msg.sender;
        relayers[msg.sender] = true;
        emit RelayerUpdated(msg.sender, true);
    }

    /// @notice Authorize or revoke a backend relayer wallet.
    function setRelayer(address relayer, bool allowed) external onlyOwner {
        if (relayer == address(0)) revert ZeroAddress();
        relayers[relayer] = allowed;
        emit RelayerUpdated(relayer, allowed);
    }

    /// @notice Transfer contract ownership.
    function transferOwnership(address newOwner) external onlyOwner {
        if (newOwner == address(0)) revert ZeroAddress();
        address prev = owner;
        owner = newOwner;
        emit OwnershipTransferred(prev, newOwner);
    }

    /// @notice Anchor a Walrus/Morse proof hash for a given market on Arc Testnet.
    /// @param marketId     Numeric market identifier on Puls.
    /// @param sha256Hash   SHA-256 digest of the exact raw UTF-8 JSON proof bytes.
    /// @param morseEntryId Morse CLI entry ID on Sui.
    /// @param walrusBlobId Walrus blob ID storing the immutable proof payload.
    /// @param proofType    1 = AI_TRADE_RECEIPT, 2 = MARKET_RESOLUTION.
    function anchorProof(
        uint256 marketId,
        bytes32 sha256Hash,
        string calldata morseEntryId,
        string calldata walrusBlobId,
        uint8 proofType
    ) external onlyRelayer {
        if (sha256Hash == bytes32(0)) revert InvalidHash();
        if (
            proofType != PROOF_TYPE_AI_TRADE_RECEIPT &&
            proofType != PROOF_TYPE_MARKET_RESOLUTION
        ) {
            revert InvalidProofType();
        }
        if (bytes(morseEntryId).length == 0) revert EmptyMorseEntryId();
        if (bytes(walrusBlobId).length == 0) revert EmptyWalrusBlobId();
        if (isAnchored[marketId][sha256Hash]) revert AlreadyAnchored();

        uint64 ts = uint64(block.timestamp);
        isAnchored[marketId][sha256Hash] = true;

        _marketProofs[marketId].push(
            ProofAnchor({
                sha256Hash: sha256Hash,
                morseEntryId: morseEntryId,
                walrusBlobId: walrusBlobId,
                proofType: proofType,
                timestamp: ts
            })
        );

        unchecked {
            totalProofs++;
        }

        emit ProofAnchored(
            marketId,
            sha256Hash,
            morseEntryId,
            walrusBlobId,
            proofType,
            ts,
            msg.sender
        );
    }

    /// @notice Return all anchored proofs for a market.
    function getMarketProofs(uint256 marketId) external view returns (ProofAnchor[] memory) {
        return _marketProofs[marketId];
    }

    /// @notice Return the number of proofs anchored for a market.
    function getMarketProofCount(uint256 marketId) external view returns (uint256) {
        return _marketProofs[marketId].length;
    }

    /// @notice Verify whether a given SHA-256 hash is anchored for a market.
    function verifyProof(uint256 marketId, bytes32 sha256Hash) external view returns (bool) {
        return isAnchored[marketId][sha256Hash];
    }
}
