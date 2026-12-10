class Canarylint < Formula
  desc "Fast linter for common mistakes in Python AI agents"
  homepage "https://github.com/cr0hn/canarylint"
  license "MIT"
  depends_on :macos

  on_arm do
    on_macos do
      url "https://github.com/cr0hn/canarylint/releases/download/v0.1.1/canarylint-v0.1.1-aarch64-apple-darwin.tar.gz"
      sha256 "ea999db29257d12d4fcae2b61a40bee9c857f332fffe0fd9aca709b88ff4ca4c"
    end
  end

  on_intel do
    on_macos do
      url "https://github.com/cr0hn/canarylint/releases/download/v0.1.1/canarylint-v0.1.1-x86_64-apple-darwin.tar.gz"
      sha256 "1ed401af4e649b8950a1284e071d0117bd118c386b36f59a5dbaf9ddde22a4b2"
    end
  end

  def install
    bin.install "canarylint"
  end

  test do
    assert_match version.to_s, shell_output("#{bin}/canarylint --version")
  end
end
