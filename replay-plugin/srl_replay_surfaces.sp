// srl_replay's surfaces: a material's $surfaceprop and each surface's step sounds, read from the game's own files.

// A material's $surfaceprop, lower case; "default" if it has none.
void MaterialSurface(const char[] material, char[] surface, int maxlen)
{
	char key[PLATFORM_MAX_PATH];
	strcopy(key, sizeof(key), material);
	StringToLower(key);
	if (g_MaterialSurf.GetString(key, surface, maxlen))
	{
		if (surface[0] == '\0')
		{
			strcopy(surface, maxlen, "default");
		}
		return;
	}
	char path[PLATFORM_MAX_PATH], found[64];
	FormatEx(path, sizeof(path), "materials/%s.vmt", key);
	bool read = false;
	// Patch materials (the map's own copies with cubemaps) include the original.
	for (int depth = 0; depth < 4 && path[0] != '\0'; depth++)
	{
		char include[PLATFORM_MAX_PATH];
		read = VmtSurface(path, found, sizeof(found), include, sizeof(include));
		if (found[0] != '\0' || !read)
		{
			break;
		}
		strcopy(path, sizeof(path), include);
	}
	StringToLower(found);
	g_MaterialSurf.SetString(key, found);
	PrintToServer("[srl_replay] material %s: %s", key,
		found[0] != '\0' ? found : (read ? "no $surfaceprop (default)" : "file not found (default)"));
	strcopy(surface, maxlen, found[0] != '\0' ? found : "default");
}

// Reads a .vmt: its $surfaceprop (in any block) and its "include". False if
// the file can't be read.
bool VmtSurface(const char[] path, char[] surface, int maxlen, char[] include, int includeLen)
{
	surface[0] = '\0';
	include[0] = '\0';
	int size = FileSize(path, true);
	if (size <= 0)
	{
		return false;
	}
	char[] text = new char[size + 2];
	if (!ReadText(path, text, size + 2))
	{
		return false;
	}
	int pos = 0, depth = 0;
	char token[PLATFORM_MAX_PATH], last[PLATFORM_MAX_PATH];
	bool haveKey = false;
	for (;;)
	{
		int type = NextToken(text, pos, token, sizeof(token));
		if (type == 0)
		{
			break;
		}
		if (type == 2)
		{
			depth++;
			haveKey = false;
			continue;
		}
		if (type == 3)
		{
			depth--;
			haveKey = false;
			continue;
		}
		if (depth == 0 || token[0] == '[')
		{
			continue;  // the shader name, or a platform condition
		}
		if (!haveKey)
		{
			strcopy(last, sizeof(last), token);
			haveKey = true;
			continue;
		}
		haveKey = false;
		if (StrEqual(last, "$surfaceprop", false) && surface[0] == '\0')
		{
			strcopy(surface, maxlen, token);
		}
		else if (StrEqual(last, "include", false) && include[0] == '\0')
		{
			strcopy(include, includeLen, token);
			ReplaceString(include, includeLen, "\\", "/");
		}
	}
	return true;
}

// Reads scripts/surfaceproperties*.txt (the files the manifest lists).
void LoadSurfaces()
{
	if (g_SurfLeft != null)
	{
		return;
	}
	g_SurfLeft = new StringMap();
	g_SurfRight = new StringMap();
	g_SurfBase = new StringMap();
	ArrayList files = new ArrayList(ByteCountToCells(PLATFORM_MAX_PATH));
	ReadPairs("scripts/surfaceproperties_manifest.txt", files, false);
	if (files.Length == 0)
	{
		files.PushString("scripts/surfaceproperties.txt");
	}
	char path[PLATFORM_MAX_PATH];
	for (int i = 0; i < files.Length; i++)
	{
		files.GetString(i, path, sizeof(path));
		ReadPairs(path, null, true);
	}
	PrintToServer("[srl_replay] %d surface files, %d surfaces with step sounds", files.Length, g_SurfLeft.Size);
	delete files;
}

// Walks a KeyValues file of `"name" { "key" "value" ... }` sections. With
// `files`, collects the values of "file" keys (the manifest); with `surfaces`,
// records each section's base and step sounds.
void ReadPairs(const char[] path, ArrayList files, bool surfaces)
{
	int size = FileSize(path, true);
	if (size <= 0)
	{
		PrintToServer("[srl_replay] can't read %s", path);
		return;
	}
	char[] text = new char[size + 2];
	if (!ReadText(path, text, size + 2))
	{
		return;
	}
	int pos = 0, depth = 0;
	char token[PLATFORM_MAX_PATH], section[64], key[64];
	bool haveKey = false;
	for (;;)
	{
		int type = NextToken(text, pos, token, sizeof(token));
		if (type == 0)
		{
			break;
		}
		if (type == 2)
		{
			depth++;
			haveKey = false;
			continue;
		}
		if (type == 3)
		{
			depth--;
			haveKey = false;
			continue;
		}
		if (token[0] == '[')
		{
			continue;  // a platform condition
		}
		if (depth == 0)
		{
			strcopy(section, sizeof(section), token);
			StringToLower(section);
			continue;
		}
		if (!haveKey)
		{
			strcopy(key, sizeof(key), token);
			haveKey = true;
			continue;
		}
		haveKey = false;
		if (files != null && StrEqual(key, "file", false))
		{
			files.PushString(token);
		}
		else if (surfaces && depth == 1)
		{
			if (StrEqual(key, "base", false))
			{
				StringToLower(token);
				g_SurfBase.SetString(section, token);
			}
			else if (StrEqual(key, "stepleft", false))
			{
				g_SurfLeft.SetString(section, token);
			}
			else if (StrEqual(key, "stepright", false))
			{
				g_SurfRight.SetString(section, token);
			}
		}
	}
}

// Reads a whole text file through the game's file system (so from the VPKs
// and the map's packed files too), every line ending in a newline.
bool ReadText(const char[] path, char[] text, int maxlen)
{
	File f = OpenFile(path, "r", true);
	if (f == null)
	{
		return false;
	}
	int n = 0;
	char line[1024];
	text[0] = '\0';
	while (n < maxlen - 2 && f.ReadLine(line, sizeof(line)))
	{
		n += strcopy(text[n], maxlen - n, line);
		if (n > 0 && text[n - 1] != '\n' && n < maxlen - 1)
		{
			text[n++] = '\n';
			text[n] = '\0';
		}
	}
	delete f;
	return true;
}

// The next token of KeyValues text: 1 a string (quoted or bare), 2 '{', 3 '}',
// 0 at the end. Skips // comments.
int NextToken(const char[] s, int &pos, char[] token, int maxlen)
{
	for (;;)
	{
		int c = s[pos];
		if (c == '\0')
		{
			return 0;
		}
		if (c == ' ' || c == '\t' || c == '\r' || c == '\n')
		{
			pos++;
			continue;
		}
		if (c == '/' && s[pos + 1] == '/')
		{
			while (s[pos] != '\0' && s[pos] != '\n')
			{
				pos++;
			}
			continue;
		}
		break;
	}
	if (s[pos] == '{')
	{
		pos++;
		return 2;
	}
	if (s[pos] == '}')
	{
		pos++;
		return 3;
	}
	int n = 0;
	if (s[pos] == '"')
	{
		pos++;
		while (s[pos] != '\0' && s[pos] != '"')
		{
			if (n < maxlen - 1)
			{
				token[n++] = s[pos];
			}
			pos++;
		}
		if (s[pos] == '"')
		{
			pos++;
		}
	}
	else
	{
		while (s[pos] != '\0' && s[pos] != ' ' && s[pos] != '\t' && s[pos] != '\r' && s[pos] != '\n'
			&& s[pos] != '{' && s[pos] != '}' && s[pos] != '"')
		{
			if (n < maxlen - 1)
			{
				token[n++] = s[pos];
			}
			pos++;
		}
	}
	token[n] = '\0';
	return 1;
}

void StringToLower(char[] s)
{
	for (int i = 0; s[i] != '\0'; i++)
	{
		s[i] = CharToLower(s[i]);
	}
}
