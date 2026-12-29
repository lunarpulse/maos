# Render with xtask render-packages. install uses the independent Python
# verifier before installing any downloaded executable, not maosctl itself.
class Maos < Formula
  desc "Minimal Agentic Operating System"
  homepage "https://github.com/lunarpulse/maos"

  releases = {
@BREW_RELEASES@
  }.freeze
  platform = OS.mac? ? "darwin" : "linux"
  arch = Hardware::CPU.arm? ? "arm64" : "amd64"
  suffix = "#{platform}-#{arch}"
  hashes = releases.fetch(suffix) { odie "This release has no binaries for #{suffix}" }
  url "@BASE_URL@/maos-#{suffix}", using: :nounzip
  version "@VERSION@" if Version.detect(stable.url).to_s != "@VERSION@"
  sha256 hashes.fetch(0)
  license any_of: ["Apache-2.0", "MIT"]
  depends_on "cryptography" => :build
  depends_on "python@3.14" => :build
  # Preserve the signed binaries; :all is deprecated and does not match paths.
  skip_clean "bin/maos", "bin/maosctl", "bin/maos-spirit", "bin/maos-registry-server", "bin/maos-wasm-runner",
             "bin/maos-policy-check", "libexec/maos/cvc5"

  %w[
    maosctl maos-spirit maos-registry-server
    maos-wasm-runner maos-policy-check maos-cvc5
  ].each_with_index do |binary, index|
    resource binary do
      url "@BASE_URL@/#{binary}-#{suffix}", using: :nounzip
      sha256 hashes.fetch(index + 1)
    end
  end

  resource "manifest" do
    url "@BASE_URL@/SHA256SUMS", using: :nounzip
    sha256 "@SHA256SUMS_HASH@"
  end

  resource "signature" do
    url "@BASE_URL@/SHA256SUMS.sig", using: :nounzip
    sha256 "@SIGNATURE_HASH@"
  end

  resource "verifier" do
    url "@BASE_URL@/verify-release.py", using: :nounzip
    sha256 "@VERIFIER_HASH@"
  end

  def install
    platform = OS.mac? ? "darwin" : "linux"
    arch = Hardware::CPU.arm? ? "arm64" : "amd64"
    suffix = "#{platform}-#{arch}"
    resources.each do |resource|
      resource.stage { buildpath.install Dir["*"] }
    end
    # Homebrew's cryptography and cffi formulae link into this site-packages.
    ENV.prepend_path "PYTHONPATH", HOMEBREW_PREFIX/"lib/python3.14/site-packages"
    names = %w[maos maosctl maos-spirit maos-registry-server maos-wasm-runner maos-policy-check]
    pubkey = "@PUBKEY@"
    system formula_opt_bin("python@3.14")/"python3.14", "verify-release.py",
           "--pubkey", pubkey, *[*names, "maos-cvc5"].map { |name| "#{name}-#{suffix}" }
    names.each { |name| bin.install "#{name}-#{suffix}" => name }
    chmod 0555, names.map { |name| bin/name }
    (libexec/"maos").install "maos-cvc5-#{suffix}" => "cvc5"
    chmod 0555, libexec/"maos/cvc5"
    (pkgshare/"cvc5-COPYING").write <<~MAOS_RENDERED_EOF
@CVC5_COPYING_INDENTED@    MAOS_RENDERED_EOF
  end

  test do
    assert_match "maos", shell_output("#{bin}/maos --version")
  end
end
