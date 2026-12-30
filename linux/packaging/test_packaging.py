"""python3 -m unittest discover -s linux/packaging"""
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

HERE = Path(__file__).parent


def newer(a, b):
    """Whether the package managers at hand sort a above b."""
    answers = []
    if shutil.which("dpkg"):
        answers.append(subprocess.run(["dpkg", "--compare-versions", a, "gt", b]).returncode == 0)
    if shutil.which("rpm"):
        out = subprocess.run(["rpm", "--eval", f'%{{lua:print(rpm.vercmp("{a}", "{b}"))}}'], capture_output=True, text=True)
        answers.append(out.stdout.strip() == "1")
    return answers


class Version(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.repo = Path(folder.name)
        shutil.copy(HERE / "version.sh", self.repo)
        self.git("init", "-q")

    def git(self, *args):
        subprocess.run(["git", "-c", "user.name=t", "-c", "user.email=t@example.invalid", "-c", "core.hooksPath=/dev/null",
                        "-c", "commit.gpgsign=false", *args], cwd=self.repo, check=True, capture_output=True)

    def commit(self, count=1):
        for _ in range(count):
            # Two equal commits made within one second would be the same commit.
            self.made = getattr(self, "made", 0) + 1
            self.git("commit", "--allow-empty", "-q", "-m", f"commit {self.made}")

    def version(self):
        return subprocess.run(["sh", str(self.repo / "version.sh")], check=True, capture_output=True, text=True).stdout.strip()

    def test_every_build_sorts_above_the_one_before(self):
        self.commit(9)
        versions = [self.version()]
        self.assertRegex(versions[0], r"^0\.0\.0\+9\.g[0-9a-f]{7}$")
        self.commit(1)
        versions.append(self.version())
        self.git("tag", "v0.1.0")
        versions.append(self.version())
        self.assertEqual(versions[-1], "0.1.0")
        for step in (1, 8, 1):
            self.commit(step)
            versions.append(self.version())
        self.git("tag", "-a", "v0.1.1", "-m", "x")
        versions.append(self.version())
        self.assertEqual(versions[-1], "0.1.1")
        for earlier, later in zip(versions, versions[1:]):
            self.assertTrue(all(newer(later, earlier)), (later, earlier))

    def test_a_release_tagged_on_main_counts_for_dev(self):
        self.commit(3)
        self.git("branch", "-M", "dev")
        before = self.version()
        self.git("checkout", "-q", "-b", "main")
        self.commit()
        self.git("tag", "v0.1.0")
        self.git("checkout", "-q", "dev")
        self.commit()
        after = self.version()
        self.assertTrue(after.startswith("0.1.0+1.g"), after)
        self.assertTrue(all(newer(after, "0.1.0")) and all(newer("0.1.0", before)))
        self.commit()
        self.assertTrue(all(newer(self.version(), after)))

    def test_ten_comes_after_nine_and_pre_releases_do_not_count(self):
        self.commit()
        for tag in ("v0.9.0", "v0.10.0", "v0.11.0-rc1"):
            self.git("tag", tag)
        self.assertEqual(self.version(), "0.10.0")

    def test_changes_that_are_not_committed_show(self):
        self.git("add", "version.sh")
        self.commit()
        self.git("tag", "v0.1.0")
        with (self.repo / "version.sh").open("a") as f:
            f.write("# changed\n")
        self.assertEqual(self.version(), "0.1.0+dirty")
        self.commit()
        self.assertRegex(self.version(), r"^0\.1\.0\+1\.g[0-9a-f]{7}\.dirty$")

    def test_other_tags_do_not_count(self):
        self.commit()
        self.git("tag", "nightly")
        self.assertTrue(self.version().startswith("0.0.0+1.g"))


if __name__ == "__main__":
    unittest.main()
