"""Run independent ideas on two local PySpark workers, keeping each time series intact."""
from __future__ import annotations

import os
import subprocess
import sys
from contextlib import contextmanager

from .config import EDGEFORAGER_ROOT
from .idea_replay import backtest_idea


def check_java() -> None:
    java = os.path.join(os.environ["JAVA_HOME"], "bin/java") if os.environ.get("JAVA_HOME") else "java"
    try:
        modules = subprocess.check_output([java, "--list-modules"], stderr=subprocess.DEVNULL,
                                          timeout=10, text=True)
        if any(line.startswith("jdk.incubator.vector@") and int(line.split("@")[1].split(".")[0]) >= 17
               for line in modules.splitlines()):
            return
    except (OSError, subprocess.SubprocessError, ValueError):
        pass
    raise ValueError("PySpark requires a full JDK 17+ with jdk.incubator.vector. Check JAVA_HOME or PATH.")


@contextmanager
def _worker_environment():
    # The JVM and Python workers inherit the launching environment. They only need local data.
    overrides = {"PYSPARK_PYTHON": sys.executable, "SPARK_LOCAL_IP": "127.0.0.1"}
    saved = {k: v for k, v in os.environ.items() if k.startswith("AWS_") or k in overrides}
    try:
        for key in saved:
            del os.environ[key]
        os.environ.update(overrides)
        yield
    finally:
        for key in overrides:
            os.environ.pop(key, None)
        os.environ.update(saved)


def run_batch(ideas: list[dict], rows: list[dict], news: list[dict], cutoff: int) -> list[dict]:
    try:
        from pyspark import SparkConf, SparkContext
    except ImportError:
        raise ValueError("Install PySpark with ./install.sh --replay --pyspark") from None

    if any(os.getenv(key) for key in ("SPARK_REMOTE", "PYSPARK_GATEWAY_PORT", "PYSPARK_SUBMIT_ARGS")):
        raise ValueError("Use a clean shell without Spark Connect, a pre-existing gateway or submit arguments.")
    check_java()
    conf = (SparkConf(loadDefaults=False).setAppName("EdgeForager replay").setMaster("local[2]")
            .set("spark.driver.host", "127.0.0.1").set("spark.driver.bindAddress", "127.0.0.1")
            .set("spark.ui.enabled", "false").set("spark.eventLog.enabled", "false")
            .set("spark.ui.showConsoleProgress", "false"))
    with _worker_environment(), SparkContext(
        conf=conf, environment={"PYTHONPATH": str(EDGEFORAGER_ROOT)}
    ) as context:
        history = context.broadcast((rows, news))

        def evaluate(idea):
            quotes, versions = history.value
            return backtest_idea(idea, quotes, versions, as_of_ts=cutoff)

        return context.parallelize(ideas, min(len(ideas), 2)).map(evaluate).collect()
