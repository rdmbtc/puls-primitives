// SPDX-License-Identifier: MIT
pragma solidity ^0.8.24;

import { Test } from "forge-std/Test.sol";
import { PulsWalrusRegistry } from "../src/PulsWalrusRegistry.sol";

contract PulsWalrusRegistryTest is Test {
    PulsWalrusRegistry registry;

    address owner = address(this);
    address relayer = address(0xA11CE);
    address stranger = address(0xBEEF);

    uint256 constant MARKET_ID = 42;
    bytes32 constant HASH_1 = sha256('{"marketId":42,"side":"YES","amountUsdc":"1.000000"}');
    bytes32 constant HASH_2 = sha256('{"marketId":42,"outcome":"YES","resolved":true}');
    string constant ENTRY_1 = "entry_0xabc123";
    string constant BLOB_1 = "blob_walrus_xyz789";

    function setUp() public {
        registry = new PulsWalrusRegistry();
        registry.setRelayer(relayer, true);
    }

    function test_AnchorAndReadProof() public {
        vm.prank(relayer);
        registry.anchorProof(MARKET_ID, HASH_1, ENTRY_1, BLOB_1, 1);

        PulsWalrusRegistry.ProofAnchor[] memory proofs = registry.getMarketProofs(MARKET_ID);
        assertEq(proofs.length, 1);
        assertEq(proofs[0].sha256Hash, HASH_1);
        assertEq(proofs[0].morseEntryId, ENTRY_1);
        assertEq(proofs[0].walrusBlobId, BLOB_1);
        assertEq(proofs[0].proofType, 1);
        assertGt(proofs[0].timestamp, 0);

        assertEq(registry.getMarketProofCount(MARKET_ID), 1);
        assertEq(registry.totalProofs(), 1);
        assertTrue(registry.verifyProof(MARKET_ID, HASH_1));
        assertFalse(registry.verifyProof(MARKET_ID, HASH_2));
    }

    function test_AnchorMultipleProofTypes() public {
        vm.startPrank(relayer);
        registry.anchorProof(MARKET_ID, HASH_1, ENTRY_1, BLOB_1, 1);
        registry.anchorProof(MARKET_ID, HASH_2, "entry_res_2", "blob_res_2", 2);
        vm.stopPrank();

        PulsWalrusRegistry.ProofAnchor[] memory proofs = registry.getMarketProofs(MARKET_ID);
        assertEq(proofs.length, 2);
        assertEq(proofs[0].proofType, 1);
        assertEq(proofs[1].proofType, 2);
    }

    function test_RevertIfNotRelayer() public {
        vm.prank(stranger);
        vm.expectRevert(PulsWalrusRegistry.NotRelayer.selector);
        registry.anchorProof(MARKET_ID, HASH_1, ENTRY_1, BLOB_1, 1);
    }

    function test_RevertOnInvalidInputs() public {
        vm.startPrank(relayer);

        vm.expectRevert(PulsWalrusRegistry.InvalidHash.selector);
        registry.anchorProof(MARKET_ID, bytes32(0), ENTRY_1, BLOB_1, 1);

        vm.expectRevert(PulsWalrusRegistry.InvalidProofType.selector);
        registry.anchorProof(MARKET_ID, HASH_1, ENTRY_1, BLOB_1, 3);

        vm.expectRevert(PulsWalrusRegistry.EmptyMorseEntryId.selector);
        registry.anchorProof(MARKET_ID, HASH_1, "", BLOB_1, 1);

        vm.expectRevert(PulsWalrusRegistry.EmptyWalrusBlobId.selector);
        registry.anchorProof(MARKET_ID, HASH_1, ENTRY_1, "", 1);

        vm.stopPrank();
    }

    function test_RevertOnDuplicateProof() public {
        vm.startPrank(relayer);
        registry.anchorProof(MARKET_ID, HASH_1, ENTRY_1, BLOB_1, 1);
        vm.expectRevert(PulsWalrusRegistry.AlreadyAnchored.selector);
        registry.anchorProof(MARKET_ID, HASH_1, ENTRY_1, BLOB_1, 1);
        vm.stopPrank();
    }
}
