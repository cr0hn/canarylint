class WriteFileTool:
    def execute(self, path, content):
        return path


def run(tool, name):
    return tool.execute(f"{name}.txt", "x")
