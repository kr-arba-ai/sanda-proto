import type { DiagramData, DocSummary, MemberEntry, User, Workspace } from './types';

const TOKEN_KEY = 'sanda_token';

export function getToken(): string | null {
  return localStorage.getItem(TOKEN_KEY);
}
function setToken(token: string | null) {
  if (token) localStorage.setItem(TOKEN_KEY, token);
  else localStorage.removeItem(TOKEN_KEY);
}

async function request<T>(path: string, init: RequestInit = {}): Promise<T> {
  const headers = new Headers(init.headers);
  const token = getToken();
  if (token) headers.set('Authorization', `Bearer ${token}`);
  if (init.body && typeof init.body === 'string') headers.set('Content-Type', 'application/json');
  const res = await fetch(path, { ...init, headers, credentials: 'include' });
  const data = (await res.json().catch(() => ({}))) as any;
  if (!res.ok) {
    throw new Error(data?.error || `요청 실패 (${res.status})`);
  }
  return data as T;
}

const json = (body: unknown): RequestInit => ({ method: 'POST', body: JSON.stringify(body) });

export const api = {
  async login(login: string, password: string): Promise<User> {
    const data = await request<{ user: User; token: string }>('/api/auth/login', json({ login, password }));
    setToken(data.token);
    return data.user;
  },
  async register(username: string, password: string, displayName: string): Promise<User> {
    const data = await request<{ user: User; token: string }>(
      '/api/auth/register',
      json({ username, password, display_name: displayName }),
    );
    setToken(data.token);
    return data.user;
  },
  async logout(): Promise<void> {
    try {
      await request('/api/auth/logout', { method: 'POST' });
    } catch {
      /* 무시 */
    }
    setToken(null);
  },
  async me(): Promise<User | null> {
    try {
      const data = await request<{ user: User }>('/api/auth/me');
      return data.user;
    } catch {
      return null;
    }
  },
  async searchUsers(q: string): Promise<User[]> {
    const data = await request<{ users: User[] }>(`/api/users?q=${encodeURIComponent(q)}`);
    return data.users;
  },
  async listWorkspaces(): Promise<Workspace[]> {
    const data = await request<{ workspaces: Workspace[] }>('/api/workspaces');
    return data.workspaces;
  },
  async createWorkspace(name: string, description: string): Promise<Workspace> {
    const data = await request<{ workspace: Workspace }>('/api/workspaces', json({ name, description }));
    return data.workspace;
  },
  async deleteWorkspace(id: string): Promise<void> {
    await request(`/api/workspaces/${id}`, { method: 'DELETE' });
  },
  async toggleFavorite(kind: 'workspace' | 'document', targetId: string): Promise<boolean> {
    const data = await request<{ is_favorite: boolean }>('/api/favorites', json({ kind, target_id: targetId }));
    return data.is_favorite;
  },
  async reorderFavorites(kind: 'workspace' | 'document', ids: string[]): Promise<void> {
    await request('/api/favorites/reorder', json({ kind, ids }));
  },
  async reorderWorkspaces(ids: string[]): Promise<void> {
    await request('/api/workspaces/reorder', json({ ids }));
  },
  async reorderDocuments(wsId: string, ids: string[]): Promise<void> {
    await request(`/api/workspaces/${wsId}/documents/reorder`, json({ ids }));
  },
  async listMembers(wsId: string): Promise<MemberEntry[]> {
    const data = await request<{ members: MemberEntry[] }>(`/api/workspaces/${wsId}/members`);
    return data.members;
  },
  async addMember(wsId: string, userId: string, role: string): Promise<void> {
    await request(`/api/workspaces/${wsId}/members`, json({ user_id: userId, role }));
  },
  async removeMember(wsId: string, userId: string): Promise<void> {
    await request(`/api/workspaces/${wsId}/members/${userId}`, { method: 'DELETE' });
  },
  async listDocuments(wsId: string): Promise<DocSummary[]> {
    const data = await request<{ documents: DocSummary[] }>(`/api/workspaces/${wsId}/documents`);
    return data.documents;
  },
  async createDocument(
    wsId: string,
    opts: { title?: string; template?: boolean; data?: DiagramData } = {},
  ): Promise<{ document: DocSummary; data: DiagramData }> {
    return request(`/api/workspaces/${wsId}/documents`, json(opts));
  },
  async getDocument(docId: string): Promise<{ document: DocSummary; data: DiagramData; title: string; my_role: string }> {
    return request(`/api/documents/${docId}`);
  },
  async saveDocument(docId: string, title: string, data: DiagramData): Promise<void> {
    await request(`/api/documents/${docId}`, {
      method: 'PUT',
      body: JSON.stringify({ title, data }),
    });
  },
  async deleteDocument(docId: string): Promise<void> {
    await request(`/api/documents/${docId}`, { method: 'DELETE' });
  },
  async setDocumentThumbnail(docId: string, assetId: string | null): Promise<DocSummary> {
    const data = await request<{ document: DocSummary }>(`/api/documents/${docId}/thumbnail`, {
      method: 'PATCH',
      body: JSON.stringify({ asset_id: assetId }),
    });
    return data.document;
  },
  async uploadAsset(file: File, workspaceId: string, documentId?: string): Promise<{ id: string; url: string }> {
    const form = new FormData();
    form.append('file', file);
    form.append('workspace_id', workspaceId);
    if (documentId) form.append('document_id', documentId);
    const data = await request<{ asset: { id: string; url: string } }>('/api/assets', {
      method: 'POST',
      body: form,
    });
    return data.asset;
  },
};
