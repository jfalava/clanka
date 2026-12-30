declare module "*.wasm" {
  const module: WebAssembly.Module;
  export default module;
}

// The tests compile the committed module from its bytes; a Worker imports it.
declare namespace WebAssembly {
  function compile(bytes: BufferSource): Promise<Module>;
}
