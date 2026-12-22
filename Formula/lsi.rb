class Lsi < Formula
  desc "Search and read a local Life Science Index"
  homepage "https://github.com/IndexScience/lsi-tools"
  url "https://github.com/IndexScience/lsi-tools/archive/refs/tags/v0.1.0.tar.gz"
  sha256 "9185436d41321ba2c9d4bd8fc490149d73f0ddde6ef0b143a5d3ce1ec049b5a8"

  depends_on "cmake" => :build
  depends_on "rust" => :build

  resource "sleep-demo" do
    url "https://github.com/IndexScience/lsi-tools/releases/download/v0.1.0/lsi-sleep-demo-v1.tar.gz"
    sha256 "602d6089eb4265ffcc1065be5fcaa2ff8e4b18694d15dd1eec85743f80fd83f4"
  end

  def install
    system "cargo", "install", *std_cargo_args
    doc.install "THIRD_PARTY.md", "READER.md"
    resource("sleep-demo").stage do
      (pkgshare/"demo").install "release.json", "core"
    end
  end

  def caveats
    <<~EOS
      Try the two eLife excerpts:
        lsi --root "#{opt_pkgshare}/demo" search sleep

      For the full index, set LSI_ROOT to a separately supplied bundle directory.
    EOS
  end

  test do
    demo = pkgshare/"demo"
    assert_match "de0285ff24d71c496f7f4238bf21901a24c3c7d5bc92d35709bb2e53973ce380", shell_output("#{bin}/lsi --root #{demo} verify core")
    result = shell_output("#{bin}/lsi --root #{demo} search sleep")
    assert_match "10.7554/elife.19334", result
    assert_match "10.7554/elife.33220", result
  end
end
