import fs from 'fs';
import path from 'path';
import 'dotenv/config';
import { createWalletClient, createPublicClient, http } from 'viem';
import { privateKeyToAccount } from 'viem/accounts';
import { arcTestnet } from 'viem/chains';

async function deploy() {
  const pk = process.env.PRIVATE_KEY;
  if (!pk) {
    console.error('❌ Set PRIVATE_KEY in .env');
    process.exit(1);
  }

  const account = privateKeyToAccount(pk.startsWith('0x') ? pk : `0x${pk}`);
  const rpcUrl = process.env.ARC_RPC_URL || undefined;
  const walletClient = createWalletClient({ account, chain: arcTestnet, transport: http(rpcUrl) });
  const publicClient = createPublicClient({ chain: arcTestnet, transport: http(rpcUrl) });

  const artifactPath = path.resolve('./out/PulsWalrusRegistry.sol/PulsWalrusRegistry.json');
  if (!fs.existsSync(artifactPath)) {
    console.error('❌ Artifact not found. Please run `forge build` first.');
    process.exit(1);
  }

  const artifact = JSON.parse(fs.readFileSync(artifactPath, 'utf-8'));
  const ABI = artifact.abi;
  const BYTECODE = artifact.bytecode.object;

  console.log(`Deploying PulsWalrusRegistry from: ${account.address}`);
  console.log('Chain: Arc Testnet (5042002)');

  const hash = await walletClient.deployContract({
    abi: ABI,
    bytecode: BYTECODE.startsWith('0x') ? BYTECODE : `0x${BYTECODE}`,
    args: [],
    gas: 1_800_000n,
  });

  console.log(`Tx: ${hash}`);
  const receipt = await publicClient.waitForTransactionReceipt({ hash });
  console.log(`\n✅ PulsWalrusRegistry deployed: ${receipt.contractAddress}`);
  console.log(`Explorer: https://testnet.arcscan.app/address/${receipt.contractAddress}`);

  if (process.env.RELAYER_ADDRESS && process.env.RELAYER_ADDRESS.toLowerCase() !== account.address.toLowerCase()) {
    console.log(`Authorizing relayer: ${process.env.RELAYER_ADDRESS}`);
    const relayerTx = await walletClient.writeContract({
      address: receipt.contractAddress,
      abi: ABI,
      functionName: 'setRelayer',
      args: [process.env.RELAYER_ADDRESS, true],
    });
    await publicClient.waitForTransactionReceipt({ hash: relayerTx });
    console.log(`✅ Relayer authorized in tx: ${relayerTx}`);
  }

  const deploymentsDir = path.resolve('./deployments');
  if (!fs.existsSync(deploymentsDir)) {
    fs.mkdirSync(deploymentsDir, { recursive: true });
  }

  fs.writeFileSync(
    path.join(deploymentsDir, 'deployed-walrus-registry.json'),
    JSON.stringify(
      {
        chainId: 5042002,
        walrusRegistryAddress: receipt.contractAddress,
        deployer: account.address,
        deployTxHash: hash,
      },
      null,
      2
    )
  );
}

deploy().catch((err) => {
  console.error(err);
  process.exit(1);
});
