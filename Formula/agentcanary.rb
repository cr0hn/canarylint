class Agentcanary < Formula
  desc "Static analysis for AI agents written in Python"
  homepage "https://github.com/cr0hn/agentcanary"
  license "MIT"
  depends_on :macos

  # Template: scripts/package-release.py --formula rewrites urls and checksums.
  on_arm do
    on_macos do
      url "https://github.com/cr0hn/agentcanary/releases/download/v0.1.0/agentcanary-v0.1.0-aarch64-apple-darwin.tar.gz"
      sha256 "0000000000000000000000000000000000000000000000000000000000000000"
    end
  end

  on_intel do
    on_macos do
      url "https://github.com/cr0hn/agentcanary/releases/download/v0.1.0/agentcanary-v0.1.0-x86_64-apple-darwin.tar.gz"
      sha256 "0000000000000000000000000000000000000000000000000000000000000000"
    end
  end

  def install
    bin.install "agentcanary"
  end

  test do
    assert_match version.to_s, shell_output("#{bin}/agentcanary --version")
  end
end
